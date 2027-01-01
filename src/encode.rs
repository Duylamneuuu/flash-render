//! FFmpeg raw RGBA command construction, streaming and export validation.
//!
//! The encoder lane validates dimensions, rate and output paths before any
//! child process exists. FFmpeg invocation is represented as an argv vector,
//! never as a shell command string. Frames are accepted one at a time in
//! presentation order, written with partial-write handling, and the managed
//! child is reaped on finalization or dropped after a failure.
//!
//! MP4 export and playback verification are external-integration boundaries:
//! they require `ffmpeg` and `ffprobe` executables on `PATH`, with runtime
//! support for the `libx264` encoder, H.264 decoding and `yuv420p` pixel
//! conversion. Those programs are not vendored or version-pinned by this crate.
//! [`probe_encoder_capabilities`] reports the actual runtime FFmpeg build;
//! [`verify_playable_video`] validates container dimensions, duration and
//! decoded frame count with ffprobe after encoding.

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{BufReader, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::process::CommandExt;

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

/// Default wall-clock limit for one non-interactive FFmpeg capability probe.
pub const ENCODER_PROBE_TIMEOUT_SECS: u64 = 5;

/// Probed FFmpeg version and advertised encoder codec names.
///
/// The probe is read-only evidence about one explicit FFmpeg executable. Codec
/// support can still vary with runtime libraries and encoder options, so export
/// errors remain authoritative; this structure exists to fail early with an
/// actionable message instead of hanging or emitting an opaque pipe failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EncoderCapabilities {
    version: String,
    codecs: std::collections::BTreeSet<String>,
}

impl EncoderCapabilities {
    /// FFmpeg version text without the leading `ffmpeg version` prefix.
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Sorted encoder codec names advertised by `ffmpeg -encoders`.
    pub fn codecs(&self) -> impl Iterator<Item = &str> {
        self.codecs.iter().map(String::as_str)
    }

    /// Whether the probed executable advertises `codec`.
    pub fn supports_codec(&self, codec: &str) -> bool {
        self.codecs.contains(codec)
    }

    /// Validate that `codec` is advertised, returning an actionable error.
    pub fn require_codec(&self, codec: &str) -> Result<(), String> {
        if codec.is_empty() {
            return Err("encoder codec name must not be empty".to_string());
        }
        if self.supports_codec(codec) {
            return Ok(());
        }
        Err(format!(
            "encoder codec '{codec}' is unavailable in FFmpeg {}; install an FFmpeg build with that encoder or choose a codec listed by 'ffmpeg -encoders'",
            self.version
        ))
    }
}

/// Probe encoder capabilities using the default bounded timeout.
///
/// Both probes are plain argv invocations (`-version` and `-encoders`) with no
/// shell string and no standard-input interaction. A missing executable,
/// non-zero status, malformed output or timeout returns an error that names the
/// executable and the recovery action.
pub fn probe_encoder_capabilities(
    program: impl AsRef<Path>,
) -> Result<EncoderCapabilities, String> {
    probe_encoder_capabilities_with_timeout(
        program,
        Duration::from_secs(ENCODER_PROBE_TIMEOUT_SECS),
    )
}

/// Probe encoder capabilities with an explicit positive timeout.
///
/// This timeout-aware form is public so callers and tests can enforce their own
/// bounded agent workflows. The timeout applies independently to the version
/// and encoder-list probes.
pub fn probe_encoder_capabilities_with_timeout(
    program: impl AsRef<Path>,
    timeout: Duration,
) -> Result<EncoderCapabilities, String> {
    if timeout.is_zero() {
        return Err("encoder capability probe timeout must be greater than zero".to_string());
    }
    let program = program.as_ref();
    let version_output = run_capture_bounded(
        program,
        &[OsStr::new("-hide_banner"), OsStr::new("-version")],
        timeout,
        "version",
    )?;
    let version_text = String::from_utf8(version_output).map_err(|error| {
        format!(
            "ffmpeg version output from {} was not UTF-8: {error}",
            program.display()
        )
    })?;
    let version = version_text
        .lines()
        .find_map(|line| line.strip_prefix("ffmpeg version "))
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| {
            format!(
                "ffmpeg version output from {} was malformed; repair the FFmpeg installation or configure a working encoder path",
                program.display()
            )
        })?
        .to_string();

    let encoders_output = run_capture_bounded(
        program,
        &[OsStr::new("-hide_banner"), OsStr::new("-encoders")],
        timeout,
        "encoder list",
    )?;
    let encoders_text = String::from_utf8(encoders_output).map_err(|error| {
        format!(
            "ffmpeg encoder list output from {} was not UTF-8: {error}",
            program.display()
        )
    })?;
    let codecs = parse_encoder_names(&encoders_text);
    if codecs.is_empty() {
        return Err(format!(
            "ffmpeg encoder list output from {} contained no codecs; repair the FFmpeg installation or configure a working encoder path",
            program.display()
        ));
    }
    Ok(EncoderCapabilities { version, codecs })
}

fn parse_encoder_names(output: &str) -> std::collections::BTreeSet<String> {
    let mut codecs = std::collections::BTreeSet::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(flags) = parts.next() else {
            continue;
        };
        let Some(codec) = parts.next() else {
            continue;
        };
        if codec != "=" && flags.len() == 6 && matches!(flags.as_bytes()[0], b'V' | b'A' | b'S') {
            codecs.insert(codec.to_string());
        }
    }
    codecs
}

fn run_capture_bounded(
    program: &Path,
    args: &[&OsStr],
    timeout: Duration,
    probe_name: &str,
) -> Result<Vec<u8>, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn().map_err(|error| {
        format!(
            "failed to spawn ffmpeg at {} for {probe_name} probe: {error}; install FFmpeg or configure the correct encoder path",
            program.display()
        )
    })?;
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg capability probe did not provide stdout".to_string())?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| "ffmpeg capability probe did not provide stderr".to_string())?;
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let (stderr_tx, stderr_rx) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout_tx.send(stdout_pipe.read_to_end(&mut output).map(|_| output));
    });
    thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stderr_tx.send(stderr_pipe.read_to_end(&mut output).map(|_| output));
    });

    let started = Instant::now();
    let mut status = None;
    let mut stdout = None;
    let mut stderr = None;
    let timed_out = loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(done)) => status = Some(done),
                Ok(None) => {}
                Err(error) => {
                    terminate_probe(&mut child);
                    return Err(format!(
                        "failed while waiting for ffmpeg {probe_name} probe at {}: {error}",
                        program.display()
                    ));
                }
            }
        }
        if stdout.is_none() {
            if let Ok(output) = stdout_rx.try_recv() {
                stdout = Some(output.map_err(|error| {
                    format!("failed to read ffmpeg {probe_name} stdout: {error}")
                })?);
            }
        }
        if stderr.is_none() {
            if let Ok(output) = stderr_rx.try_recv() {
                stderr = Some(output.map_err(|error| {
                    format!("failed to read ffmpeg {probe_name} stderr: {error}")
                })?);
            }
        }
        if status.is_some() && stdout.is_some() && stderr.is_some() {
            break false;
        }
        if started.elapsed() >= timeout {
            break true;
        }
        thread::sleep(Duration::from_millis(5));
    };
    if timed_out {
        terminate_probe(&mut child);
        return Err(format!(
            "ffmpeg {probe_name} probe at {} timed out after {:?}; check the encoder installation or configure a responsive FFmpeg path",
            program.display(),
            timeout
        ));
    }

    let status = status.expect("completed probe has an exit status");
    let stdout = stdout.expect("completed probe has stdout");
    let stderr = stderr.expect("completed probe has stderr");
    if !status.success() {
        let detail = String::from_utf8_lossy(&stderr);
        let detail = detail.trim();
        return Err(format!(
            "ffmpeg {probe_name} probe at {} exited with {status}: {detail}; repair the FFmpeg installation or configure a working encoder path",
            program.display()
        ));
    }
    Ok(stdout)
}

fn terminate_probe(child: &mut Child) {
    #[cfg(unix)]
    {
        // The probe is started in its own process group. A wrapper can exit or
        // die while a descendant still holds the output pipes; SIGKILL to the
        // group closes those writers instead of letting pipe EOF decide the
        // deadline. `kill` is invoked as an argv vector, never through a shell.
        let group = child.id().to_string();
        let _ = Command::new("kill")
            .arg("-KILL")
            .arg("--")
            .arg(format!("-{group}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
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

/// Validated streaming export of transparent RGBA8 frames as a PNG sequence.
///
/// Frames are staged in a hidden directory inside an explicit existing output
/// root and are visible only after [`PngSequenceExport::finish`] publishes the
/// complete sequence directory. Files inside that directory are named
/// `frame-000000.png`, `frame-000001.png`, and so on in presentation order. The
/// exporter keeps no queued frame bytes in memory. If a write fails, the frame
/// count does not advance and the exporter is poisoned until that same frame is
/// retried successfully. Dropping or finishing with an error removes only frame
/// files this exporter successfully created and leaves no final directory that
/// could be mistaken for a successful export.
#[derive(Debug)]
pub struct PngSequenceExport {
    width: u32,
    height: u32,
    output_root: PathBuf,
    sequence_name: String,
    staging_root: Option<PathBuf>,
    frames_written: u64,
    unresolved_write_failure: bool,
}

impl PngSequenceExport {
    /// Validate dimensions, an explicit existing output-root directory, and a
    /// final sequence directory name.
    ///
    /// PNG preserves alpha and does not require the even dimensions imposed by
    /// `yuv420p`; the shared nonzero, axis and pixel-count bounds still apply.
    /// The root must already be a directory so a typo cannot create output in
    /// an unintended location. `sequence_name` must be one relative file name,
    /// not a nested or escaping path.
    pub fn new(
        width: u32,
        height: u32,
        output_root: impl Into<PathBuf>,
        sequence_name: impl Into<String>,
    ) -> Result<PngSequenceExport, String> {
        validate_frame_dimensions(width, height)?;
        let output_root = output_root.into();
        validate_output_root(&output_root)?;
        let sequence_name = sequence_name.into();
        validate_sequence_name(&sequence_name)?;
        let staging_root = output_root.join(format!(".{sequence_name}.tmp-{}", std::process::id()));
        fs::create_dir(&staging_root).map_err(|error| {
            format!(
                "failed to create png staging directory {}: {error}",
                staging_root.display()
            )
        })?;
        Ok(PngSequenceExport {
            width,
            height,
            output_root,
            sequence_name,
            staging_root: Some(staging_root),
            frames_written: 0,
            unresolved_write_failure: false,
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

    /// Explicit directory containing the final sequence directory.
    pub fn output_root(&self) -> &Path {
        &self.output_root
    }

    /// Final sequence directory published by [`PngSequenceExport::finish`].
    pub fn sequence_path(&self) -> PathBuf {
        self.output_root.join(&self.sequence_name)
    }

    /// Number of complete frames encoded in the unpublished staging directory.
    pub fn frames_written(&self) -> u64 {
        self.frames_written
    }

    /// Final path for a sequence index after publication. This does not touch
    /// the file system.
    pub fn frame_path(&self, index: u64) -> PathBuf {
        self.sequence_path().join(format!("frame-{index:06}.png"))
    }

    /// Encode one tightly packed RGBA8 frame into the hidden staging directory.
    ///
    /// `frame` must be exactly `width * height * 4` bytes. Wrong-sized input is
    /// rejected before the file system is touched and does not poison the
    /// exporter. A failed encode removes the partial frame file when this
    /// exporter created it and does not advance the frame count. The same frame
    /// must be retried successfully before [`PngSequenceExport::finish`] can
    /// publish the sequence.
    pub fn write_frame(&mut self, frame: &[u8]) -> Result<(), String> {
        let expected = self.width as usize * self.height as usize * BYTES_PER_PIXEL;
        if frame.len() != expected {
            return Err(format!(
                "png frame byte length {} does not match expected {expected}",
                frame.len()
            ));
        }
        let index = self.frames_written;
        let staging_root = self
            .staging_root
            .as_ref()
            .ok_or_else(|| "png sequence export is already finished".to_string())?;
        let staged_path = staging_root.join(format!("frame-{index:06}.png"));
        match write_png_file(self.width, self.height, frame, &staged_path) {
            Ok(()) => {
                self.frames_written += 1;
                self.unresolved_write_failure = false;
                Ok(())
            }
            Err(error) => {
                self.unresolved_write_failure = true;
                Err(error)
            }
        }
    }

    /// Publish the complete sequence directory and return its path.
    ///
    /// At least one frame is required. Publication uses one directory rename
    /// after every frame has encoded successfully. An existing final path is
    /// rejected rather than overwritten. If this method returns an error, the
    /// consumed exporter's drop cleanup removes owned staged frame files and
    /// no final success directory is produced.
    pub fn finish(mut self) -> Result<PathBuf, String> {
        if self.unresolved_write_failure {
            return Err(
                "png sequence export has an unresolved write failure; retry the failed frame"
                    .to_string(),
            );
        }
        if self.frames_written == 0 {
            return Err("png sequence export requires at least one frame".to_string());
        }
        let final_path = self.sequence_path();
        if final_path.exists() {
            return Err(format!(
                "png sequence output {} already exists; refusing to overwrite",
                final_path.display()
            ));
        }
        let staging_root = self
            .staging_root
            .as_ref()
            .ok_or_else(|| "png sequence export is already finished".to_string())?;
        fs::rename(staging_root, &final_path).map_err(|error| {
            format!(
                "failed to publish png sequence {}: {error}",
                final_path.display()
            )
        })?;
        self.staging_root = None;
        Ok(final_path)
    }
}

impl Drop for PngSequenceExport {
    fn drop(&mut self) {
        if let Some(staging_root) = self.staging_root.take() {
            cleanup_png_staging(&staging_root, self.frames_written);
        }
    }
}

static CACHE_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Atomic lossless storage for individual RGBA8 frame cache entries.
///
/// Entries are indexed PNG files in one explicit existing cache directory.
/// PNG is lossless for the tightly packed straight RGBA8 data used by the
/// renderer, and its chunk checksums make truncated or corrupted entries fail
/// during decoding. A write encodes and synchronizes a unique hidden temporary
/// file in the same directory, then publishes it with one rename. A failure
/// before that rename cannot modify a previously published good entry; a
/// process interruption can leave only reserved `.frame-*.tmp-*` files, which
/// [`LosslessFrameCache::recover_interrupted`] removes without touching final
/// entries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LosslessFrameCache {
    width: u32,
    height: u32,
    cache_root: PathBuf,
}

impl LosslessFrameCache {
    /// Open an explicit existing cache directory for frames of one exact size.
    pub fn new(
        width: u32,
        height: u32,
        cache_root: impl Into<PathBuf>,
    ) -> Result<LosslessFrameCache, String> {
        validate_frame_dimensions(width, height)?;
        let cache_root = cache_root.into();
        validate_output_root(&cache_root)?;
        Ok(LosslessFrameCache {
            width,
            height,
            cache_root,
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

    /// Explicit cache directory containing final entries.
    pub fn cache_root(&self) -> &Path {
        &self.cache_root
    }

    /// Byte length of one tightly packed RGBA8 frame.
    pub fn frame_byte_len(&self) -> usize {
        self.width as usize * self.height as usize * BYTES_PER_PIXEL
    }

    /// Stable final path for one frame index. This does not touch the file system.
    pub fn entry_path(&self, index: u32) -> PathBuf {
        self.cache_root.join(format!("frame-{index:06}.png"))
    }

    /// Atomically write one lossless frame entry and return its final path.
    ///
    /// `frame` must have exactly [`LosslessFrameCache::frame_byte_len`] bytes;
    /// wrong-sized input is rejected before touching the cache. If a complete
    /// valid entry already exists it is replaced only after the replacement is
    /// fully encoded and synchronized. An error while creating, encoding or
    /// publishing the temporary file preserves that existing entry.
    pub fn write_frame(&self, index: u32, frame: &[u8]) -> Result<PathBuf, String> {
        let expected = self.frame_byte_len();
        if frame.len() != expected {
            return Err(format!(
                "cache frame byte length {} does not match expected {expected}",
                frame.len()
            ));
        }
        let final_path = self.entry_path(index);
        let counter = CACHE_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let temp_path = self.cache_root.join(format!(
            ".frame-{index:06}.png.tmp-{}-{counter}",
            std::process::id()
        ));
        write_png_file(self.width, self.height, frame, &temp_path).map_err(|error| {
            format!(
                "failed to write temporary cache entry {}: {error}",
                temp_path.display()
            )
        })?;
        if let Err(error) = fs::rename(&temp_path, &final_path) {
            let _ = fs::remove_file(&temp_path);
            return Err(format!(
                "failed to publish cache entry {}: {error}",
                final_path.display()
            ));
        }
        Ok(final_path)
    }

    /// Read and losslessly decode one published frame entry.
    ///
    /// The PNG must encode exactly this cache's width, height, RGBA8 color
    /// type and byte length. Truncation, checksum failure, wrong dimensions
    /// and unsupported color data are errors; the malformed file is left in
    /// place for the cache owner to inspect or replace.
    pub fn read_frame(&self, index: u32) -> Result<Vec<u8>, String> {
        let path = self.entry_path(index);
        let file = fs::File::open(&path)
            .map_err(|error| format!("failed to open cache entry {}: {error}", path.display()))?;
        decode_png_frame(self.width, self.height, file)
            .map_err(|error| format!("invalid cache entry {}: {error}", path.display()))
    }

    /// Remove reserved temporary files left by interrupted writes.
    ///
    /// Only regular files and symlinks whose names are inside this cache's
    /// reserved `.frame-*.tmp-*` namespace are removed. Final `frame-*.png`
    /// entries, unrelated files and directories are never touched. Returns the
    /// number of temporary entries removed.
    pub fn recover_interrupted(&self) -> Result<usize, String> {
        let mut recovered = 0;
        let entries = fs::read_dir(&self.cache_root).map_err(|error| {
            format!(
                "failed to scan cache directory {}: {error}",
                self.cache_root.display()
            )
        })?;
        for entry in entries {
            let entry = entry.map_err(|error| {
                format!(
                    "failed to read cache directory {} entry: {error}",
                    self.cache_root.display()
                )
            })?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if !(name.starts_with(".frame-") && name.contains(".tmp-")) {
                continue;
            }
            let path = entry.path();
            let owned_file = path
                .symlink_metadata()
                .map(|metadata| metadata.file_type().is_file() || metadata.file_type().is_symlink())
                .unwrap_or(false);
            if !owned_file {
                continue;
            }
            fs::remove_file(&path).map_err(|error| {
                format!(
                    "failed to remove interrupted cache temporary {}: {error}",
                    path.display()
                )
            })?;
            recovered += 1;
        }
        Ok(recovered)
    }
}

fn decode_png_frame(width: u32, height: u32, mut file: fs::File) -> Result<Vec<u8>, String> {
    validate_png_iend_trailer(&mut file)?;
    let decoder = png::Decoder::new(BufReader::new(file));
    let mut reader = decoder
        .read_info()
        .map_err(|error| format!("failed to read png header: {error}"))?;
    let header = reader.info();
    if header.width != width || header.height != height {
        return Err(format!(
            "png dimensions {}x{} do not match expected {width}x{height}",
            header.width, header.height
        ));
    }
    if header.color_type != png::ColorType::Rgba || header.bit_depth != png::BitDepth::Eight {
        return Err("png color type or bit depth is not RGBA8".to_string());
    }
    let expected = width as usize * height as usize * BYTES_PER_PIXEL;
    let capacity = reader
        .output_buffer_size()
        .ok_or_else(|| "png output buffer size is unknown".to_string())?;
    if capacity < expected {
        return Err(format!(
            "png output buffer size {capacity} is smaller than expected {expected}"
        ));
    }
    let mut bytes = vec![0; capacity];
    let frame = reader
        .next_frame(&mut bytes)
        .map_err(|error| format!("failed to decode png image data: {error}"))?;
    bytes.truncate(frame.buffer_size());
    if bytes.len() != expected {
        return Err(format!(
            "decoded frame byte length {} does not match expected {expected}",
            bytes.len()
        ));
    }
    reader
        .finish()
        .map_err(|error| format!("png stream is truncated or malformed: {error}"))?;
    Ok(bytes)
}

fn validate_png_iend_trailer(file: &mut fs::File) -> Result<(), String> {
    const IEND_TRAILER: [u8; 12] = [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];
    let len = file
        .metadata()
        .map_err(|error| format!("failed to inspect png length: {error}"))?
        .len();
    if len < IEND_TRAILER.len() as u64 {
        return Err("png stream is truncated before the IEND trailer".to_string());
    }
    file.seek(SeekFrom::End(-(IEND_TRAILER.len() as i64)))
        .map_err(|error| format!("failed to seek to png trailer: {error}"))?;
    let mut trailer = [0; 12];
    file.read_exact(&mut trailer)
        .map_err(|error| format!("failed to read png trailer: {error}"))?;
    if trailer != IEND_TRAILER {
        return Err("png stream does not end at its IEND trailer".to_string());
    }
    file.rewind()
        .map_err(|error| format!("failed to rewind png input: {error}"))
}

fn write_png_file(width: u32, height: u32, frame: &[u8], path: &Path) -> Result<(), String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("failed to create png {}: {error}", path.display()))?;
    let result = write_png_encoded(width, height, frame, file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn write_png_encoded(width: u32, height: u32, frame: &[u8], file: fs::File) -> Result<(), String> {
    let sync_file = file
        .try_clone()
        .map_err(|error| format!("failed to clone png handle: {error}"))?;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("failed to write png header: {error}"))?;
    writer
        .write_image_data(frame)
        .map_err(|error| format!("failed to write png image data: {error}"))?;
    writer
        .finish()
        .map_err(|error| format!("failed to finish png: {error}"))?;
    sync_file
        .sync_all()
        .map_err(|error| format!("failed to synchronize png: {error}"))
}

fn cleanup_png_staging(staging_root: &Path, frames_written: u64) {
    for index in 0..frames_written {
        let path = staging_root.join(format!("frame-{index:06}.png"));
        let owned_file = path
            .symlink_metadata()
            .map(|metadata| metadata.file_type().is_file() || metadata.file_type().is_symlink())
            .unwrap_or(false);
        if owned_file {
            let _ = fs::remove_file(path);
        }
    }
    let _ = fs::remove_dir(staging_root);
}

fn validate_sequence_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("png sequence name must be non-empty".to_string());
    }
    if name.contains('\0') {
        return Err("png sequence name must not contain NUL bytes".to_string());
    }
    if name == "." || name == ".." || name.contains('/') || name.contains('\\') {
        return Err("png sequence name must be one non-escaping file name".to_string());
    }
    if name.starts_with('-') {
        return Err("png sequence name must not begin with '-'".to_string());
    }
    Ok(())
}

fn validate_output_root(path: &Path) -> Result<(), String> {
    let value = path.as_os_str();
    if value.is_empty() {
        return Err("png output root path must be non-empty".to_string());
    }
    if value.as_encoded_bytes().contains(&0) {
        return Err("png output root path must not contain NUL bytes".to_string());
    }
    if value.as_encoded_bytes().first() == Some(&b'-') {
        return Err(
            "png output root path must not begin with '-'; use ./ to make it explicit".to_string(),
        );
    }
    if !path.is_dir() {
        return Err(format!(
            "png output root {} must be an existing directory",
            path.display()
        ));
    }
    Ok(())
}

/// Maximum absolute duration difference accepted when validating a playable
/// MP4. One millisecond absorbs container timebase and ffprobe decimal-output
/// rounding without masking a missing or duplicated frame at supported rates.
pub const PLAYABLE_DURATION_TOLERANCE_SECONDS: f64 = 0.001;

/// Playback metadata decoded from the first video stream of a finished media
/// file.
///
/// `frames` is ffprobe's `nb_read_frames` gathered with `-count_frames`, so it
/// is evidence that the stream was actually decoded rather than only a header
/// or edit-list value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VideoMetadata {
    width: u32,
    height: u32,
    duration_seconds: f64,
    frames: u32,
}

impl VideoMetadata {
    /// Video width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Video height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Stream duration in seconds as reported by ffprobe.
    pub fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    /// Number of frames decoded by ffprobe.
    pub fn frames(&self) -> u32 {
        self.frames
    }
}

fn parse_video_metadata_csv(stdout: &str) -> Result<VideoMetadata, String> {
    let line = stdout.trim();
    let fields: Vec<&str> = line.split(',').collect();
    if fields.len() != 4 {
        return Err(format!(
            "ffprobe video metadata was malformed: expected 4 csv fields, got {} in {line:?}",
            fields.len()
        ));
    }
    let width = fields[0]
        .parse::<u32>()
        .map_err(|error| format!("ffprobe video width was not an integer: {error}"))?;
    let height = fields[1]
        .parse::<u32>()
        .map_err(|error| format!("ffprobe video height was not an integer: {error}"))?;
    let duration_seconds = fields[2]
        .parse::<f64>()
        .map_err(|error| format!("ffprobe video duration was not numeric: {error}"))?;
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return Err(format!(
            "ffprobe video duration {duration_seconds} must be finite and positive"
        ));
    }
    let frames = fields[3]
        .parse::<u32>()
        .map_err(|error| format!("ffprobe frame count was not an integer: {error}"))?;
    if width == 0 || height == 0 {
        return Err(format!(
            "ffprobe video dimensions {width}x{height} must be nonzero"
        ));
    }
    Ok(VideoMetadata {
        width,
        height,
        duration_seconds,
        frames,
    })
}

/// Probe width, height, duration and decoded frame count for the first video
/// stream of a finished media file with ffprobe.
///
/// The input path must satisfy the same explicit-path rules as encoder output.
/// ffprobe is invoked as an argv vector with no shell. Both spawn failure and
/// a non-zero ffprobe status are propagated with stderr when available.
pub fn probe_video_metadata(path: &Path) -> Result<VideoMetadata, String> {
    validate_output_path(path, "probe input")?;
    let output = Command::new("ffprobe")
        .args([
            OsStr::new("-v"),
            OsStr::new("error"),
            OsStr::new("-select_streams"),
            OsStr::new("v:0"),
            OsStr::new("-count_frames"),
            OsStr::new("-show_entries"),
            OsStr::new("stream=width,height,duration,nb_read_frames"),
            OsStr::new("-of"),
            OsStr::new("csv=p=0"),
            path.as_os_str(),
        ])
        .output()
        .map_err(|error| format!("failed to spawn ffprobe: {error}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    if !output.status.success() {
        return Err(format!("ffprobe exited with {}: {stderr}", output.status));
    }
    if !stderr.is_empty() {
        return Err(format!(
            "ffprobe reported video decode errors while probing {}: {stderr}",
            path.display()
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_video_metadata_csv(&stdout)
}

/// Probe only the decoded video frame count of a finished media file with
/// ffprobe.
///
/// This compatibility helper intentionally does not require stream duration
/// metadata: containers such as Matroska can expose a valid decoded frame
/// count while ffprobe reports duration as `N/A`. Use [`probe_video_metadata`]
/// or [`verify_playable_video`] when validating complete MP4 playback metadata.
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

/// Verify that a finished MP4 has the expected dimensions, decoded frame count
/// and streaming duration.
///
/// Duration is compared with `expected_frames / fps` within
/// [`PLAYABLE_DURATION_TOLERANCE_SECONDS`]. The check does not inspect codec
/// branding or player compatibility beyond ffprobe successfully decoding every
/// counted frame; runtime FFmpeg/H.264 support remains an external dependency.
pub fn verify_playable_video(
    path: &Path,
    width: u32,
    height: u32,
    fps: u32,
    expected_frames: u32,
) -> Result<VideoMetadata, String> {
    validate_yuv420p_dimensions(width, height)?;
    validate_fps(fps)?;
    if expected_frames == 0 {
        return Err("expected_frames must be greater than zero".to_string());
    }
    let metadata = probe_video_metadata(path)?;
    if metadata.width != width || metadata.height != height {
        return Err(format!(
            "video dimensions {}x{} do not match expected {width}x{height}",
            metadata.width, metadata.height
        ));
    }
    if metadata.frames != expected_frames {
        return Err(format!(
            "decoded frame count {} does not match expected {expected_frames}",
            metadata.frames
        ));
    }
    let expected_duration = f64::from(expected_frames) / f64::from(fps);
    let difference = (metadata.duration_seconds - expected_duration).abs();
    if difference > PLAYABLE_DURATION_TOLERANCE_SECONDS {
        return Err(format!(
            "video duration {} seconds differs from expected {expected_duration} seconds by {difference}, exceeding tolerance {PLAYABLE_DURATION_TOLERANCE_SECONDS}",
            metadata.duration_seconds
        ));
    }
    Ok(metadata)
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
