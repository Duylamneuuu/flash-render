//! FFmpeg raw RGBA command construction and export validation.
//!
//! The M1 encoder lane validates dimensions, rate and output paths before any
//! child process exists. FFmpeg invocation is represented as an argv vector,
//! never as a shell command string. Streaming frames, process lifecycle
//! management and container probing are implemented by later encode cards.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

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
