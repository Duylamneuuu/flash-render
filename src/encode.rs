//! FFmpeg raw RGBA command construction, streaming and export validation.
//!
//! The encoder lane validates dimensions, rate and output paths before any
//! child process exists. FFmpeg invocation is represented as an argv vector,
//! never as a shell command string. Frames are accepted one at a time in
//! presentation order, written with partial-write handling, and the managed
//! child is reaped on finalization or dropped after a failure.

use std::ffi::{OsStr, OsString};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// Maximum width or height accepted for one raw frame.
pub const MAX_AXIS: u32 = 8192;
/// Maximum number of pixels accepted for one raw frame.
pub const MAX_PIXELS: u64 = 16_777_216;
/// Bytes in one tightly packed RGBA8 pixel.
pub const BYTES_PER_PIXEL: usize = 4;
/// Maximum frame rate shared with the scene and motion contracts.
pub const MAX_FPS: u32 = 240;

/// Validated settings for exporting a raw RGBA8 stream with FFmpeg.
///
/// The output pixel conversion is fixed to `yuv420p`, so both dimensions must
/// be even. Width, height and pixel-count checks run before any allocation or
/// subprocess work can occur.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RawVideoExport {
    width: u32,
    height: u32,
    fps: u32,
    output: PathBuf,
}

impl RawVideoExport {
    /// Validate raw RGBA export settings.
    ///
    /// `fps` must be in `1..=240`. `output` must be a non-empty explicit file
    /// path, must not contain NUL, and must not begin with `-` because FFmpeg
    /// would parse such a final argv element as an option. Paths containing
    /// spaces are valid and remain one argv element.
    pub fn new(
        width: u32,
        height: u32,
        fps: u32,
        output: impl Into<PathBuf>,
    ) -> Result<RawVideoExport, String> {
        validate_yuv420p_dimensions(width, height)?;
        validate_fps(fps)?;
        let output = output.into();
        validate_output_path(&output, "output")?;
        Ok(RawVideoExport {
            width,
            height,
            fps,
            output,
        })
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Frames per second passed to FFmpeg.
    pub fn fps(&self) -> u32 {
        self.fps
    }

    /// Explicit output path passed as one final argv element.
    pub fn output(&self) -> &Path {
        &self.output
    }

    /// Byte length of one tightly packed RGBA8 frame.
    pub fn frame_byte_len(&self) -> usize {
        self.width as usize * self.height as usize * BYTES_PER_PIXEL
    }

    /// Build the FFmpeg argv vector for a raw RGBA8 stream on standard input.
    ///
    /// The first element is the executable name. Every option, value and path
    /// is a separate element; in particular, paths containing spaces are not
    /// split or shell-escaped. Input format, dimensions, rate, input pixel
    /// format, output codec and output pixel format are all explicit.
    pub fn ffmpeg_raw_rgba_argv(&self) -> Vec<OsString> {
        vec![
            OsString::from("ffmpeg"),
            OsString::from("-v"),
            OsString::from("error"),
            OsString::from("-f"),
            OsString::from("rawvideo"),
            OsString::from("-pix_fmt"),
            OsString::from("rgba"),
            OsString::from("-s"),
            OsString::from(format!("{}x{}", self.width, self.height)),
            OsString::from("-r"),
            OsString::from(self.fps.to_string()),
            OsString::from("-i"),
            OsString::from("pipe:0"),
            OsString::from("-an"),
            OsString::from("-c:v"),
            OsString::from("libx264"),
            OsString::from("-pix_fmt"),
            OsString::from("yuv420p"),
            self.output.as_os_str().to_owned(),
        ]
    }
}

/// Managed streaming FFmpeg child for raw RGBA frames.
///
/// Frames must be supplied in presentation order and each must be exactly
/// [`RawVideoExport::frame_byte_len`] bytes. The interface stores no queued
/// frames: every call writes one complete frame or returns an error. Closing
/// the input and waiting for the child is explicit through
/// [`FFmpegEncoder::finish`]. If the encoder is dropped after a write or spawn
/// failure, the child input is closed, a still-running child is killed, and
/// the process is reaped.
pub struct FFmpegEncoder {
    export: RawVideoExport,
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    frames_written: u64,
}

impl FFmpegEncoder {
    /// Spawn `ffmpeg` with the validated raw RGBA argv.
    pub fn spawn(export: RawVideoExport) -> Result<Self, String> {
        let argv = export.ffmpeg_raw_rgba_argv();
        let mut command = Command::new(&argv[0]);
        command
            .args(&argv[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|error| format!("failed to spawn ffmpeg: {error}"))?;
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("ffmpeg child did not provide a stdin pipe".to_string());
        };
        Ok(FFmpegEncoder {
            export,
            child: Some(child),
            stdin: Some(stdin),
            frames_written: 0,
        })
    }

    /// Number of complete frames accepted by the encoder.
    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    /// Write one complete frame in presentation order.
    ///
    /// `write_all` handles partial writes. A wrong-sized frame is rejected
    /// before touching the pipe. If the pipe fails, including a broken pipe
    /// after FFmpeg exits early, the child is aborted and reaped before the
    /// error is returned.
    pub fn write_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        let expected = self.export.frame_byte_len();
        if frame.len() != expected {
            return Err(format!(
                "frame byte length {} does not match expected {expected}",
                frame.len()
            ));
        }
        let frame_index = self.frames_written;
        let Some(stdin) = self.stdin.as_mut() else {
            return Err("ffmpeg stdin is already closed".to_string());
        };
        if let Err(error) = stdin.write_all(frame) {
            let detail = if error.kind() == ErrorKind::BrokenPipe {
                format!("broken pipe: {error}")
            } else {
                error.to_string()
            };
            self.abort();
            return Err(format!(
                "failed to write frame {frame_index} ({expected} bytes): {detail}"
            ));
        }
        self.frames_written += 1;
        Ok(())
    }

    /// Close FFmpeg input, wait for completion, and validate the exit status.
    ///
    /// The child is always consumed and reaped by this call. A non-zero exit
    /// status is returned with FFmpeg's stderr when available.
    pub fn finish(mut self) -> Result<(), String> {
        drop(self.stdin.take());
        let child = self
            .child
            .take()
            .ok_or_else(|| "ffmpeg child is no longer running".to_string())?;
        let frames = self.frames_written;
        let output = child
            .wait_with_output()
            .map_err(|error| format!("failed to wait for ffmpeg: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        if stderr.is_empty() {
            Err(format!(
                "ffmpeg exited with {} after {frames} frames",
                output.status
            ))
        } else {
            Err(format!(
                "ffmpeg exited with {} after {frames} frames: {stderr}",
                output.status
            ))
        }
    }

    fn abort(&mut self) {
        drop(self.stdin.take());
        if let Some(mut child) = self.child.take() {
            match child.try_wait() {
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
    }
}

impl Drop for FFmpegEncoder {
    fn drop(&mut self) {
        self.abort();
    }
}

/// Probe the decoded video frame count of a finished media file with ffprobe.
///
/// The input path must satisfy the same explicit-path rules as encoder output.
/// ffprobe is invoked as an argv vector with no shell. Both spawn failure and
/// a non-zero ffprobe status are propagated with stderr when available.
pub fn probe_video_frame_count(path: &Path) -> Result<u32, String> {
    validate_output_path(path, "probe input")?;
    let output = Command::new("ffprobe")
        .args([
            OsStr::new("-v"),
            OsStr::new("error"),
            OsStr::new("-select_streams"),
            OsStr::new("v:0"),
            OsStr::new("-count_frames"),
            OsStr::new("-show_entries"),
            OsStr::new("stream=nb_read_frames"),
            OsStr::new("-of"),
            OsStr::new("csv=p=0"),
            path.as_os_str(),
        ])
        .output()
        .map_err(|error| format!("failed to spawn ffprobe: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        return Err(format!("ffprobe exited with {}: {stderr}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .trim()
        .parse::<u32>()
        .map_err(|error| format!("ffprobe frame count was not an integer: {error}"))
}

/// Validate raw RGBA frame dimensions before allocation or export.
///
/// Dimensions must be non-zero and within the shared axis and total-pixel
/// bounds. This validator is pixel-format independent; use
/// [`validate_yuv420p_dimensions`] when encoding through `yuv420p`.
pub fn validate_frame_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 {
        return Err("width must be greater than zero".to_string());
    }
    if height == 0 {
        return Err("height must be greater than zero".to_string());
    }
    if width > MAX_AXIS {
        return Err(format!("width {width} exceeds maximum {MAX_AXIS}"));
    }
    if height > MAX_AXIS {
        return Err(format!("height {height} exceeds maximum {MAX_AXIS}"));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| "pixels overflowed while multiplying width by height".to_string())?;
    if pixels > MAX_PIXELS {
        return Err(format!("pixels {pixels} exceeds maximum {MAX_PIXELS}"));
    }
    Ok(())
}

/// Validate dimensions for FFmpeg's `yuv420p` conversion, which requires even
/// width and height in addition to the raw frame bounds.
pub fn validate_yuv420p_dimensions(width: u32, height: u32) -> Result<(), String> {
    validate_frame_dimensions(width, height)?;
    if !width.is_multiple_of(2) {
        return Err(format!("width {width} must be even for yuv420p"));
    }
    if !height.is_multiple_of(2) {
        return Err(format!("height {height} must be even for yuv420p"));
    }
    Ok(())
}

/// Validate a frame rate shared with the v1 scene contract.
pub fn validate_fps(fps: u32) -> Result<(), String> {
    if fps == 0 || fps > MAX_FPS {
        return Err(format!("fps {fps} outside 1..={MAX_FPS}"));
    }
    Ok(())
}

/// Validate an explicit PNG output path without touching the file system.
///
/// The path must be non-empty, NUL-free, have a file name, avoid a leading
/// dash at the path start, and use a case-insensitive `.png` extension.
pub fn validate_png_path(path: &Path) -> Result<(), String> {
    validate_output_path(path, "png output")?;
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    if extension.as_deref() != Some("png") {
        return Err("png output path must use the .png extension".to_string());
    }
    Ok(())
}

fn validate_output_path(path: &Path, field: &str) -> Result<(), String> {
    let value = path.as_os_str();
    if value.is_empty() {
        return Err(format!("{field} path must be non-empty"));
    }
    if value.as_encoded_bytes().contains(&0) {
        return Err(format!("{field} path must not contain NUL bytes"));
    }
    if value.as_encoded_bytes().first() == Some(&b'-') {
        return Err(format!(
            "{field} path must not begin with '-'; use ./ to make it explicit"
        ));
    }
    if path.file_name().is_none() {
        return Err(format!("{field} path must include a file name"));
    }
    Ok(())
}
