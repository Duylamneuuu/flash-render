//! Bounded PNG decoding, RGBA image scaling, preview downsampling, and fit math.
//!
//! Scaling operates on tightly packed straight RGBA8 bytes in row-major order.
//! Nearest-neighbor sampling uses destination pixel centers. Preview
//! downsampling uses exact area-weighted premultiplied-alpha box filtering.
//! Aspect fitting centers the largest integer-sized rectangle that fits inside
//! the target without exceeding either target axis.

use crate::canvas::{Frame, BYTES_PER_PIXEL, MAX_AXIS, MAX_PIXELS};
use png::{BitDepth, ColorType, Decoder, Limits, OutputInfo, Transformations};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::Hasher;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A centered aspect-preserving rectangle inside a target viewport.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Fit {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

fn validate_dimensions(width: u32, height: u32, label: &str) -> Result<u64, String> {
    if width == 0 {
        return Err(format!("{label} width must be greater than zero"));
    }
    if height == 0 {
        return Err(format!("{label} height must be greater than zero"));
    }
    if width > MAX_AXIS {
        return Err(format!("{label} width {width} exceeds maximum {MAX_AXIS}"));
    }
    if height > MAX_AXIS {
        return Err(format!(
            "{label} height {height} exceeds maximum {MAX_AXIS}"
        ));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| format!("{label} pixels overflowed"))?;
    if pixels > MAX_PIXELS {
        return Err(format!(
            "{label} pixels {pixels} exceeds maximum {MAX_PIXELS}"
        ));
    }
    Ok(pixels)
}

fn rgba_len(width: u32, height: u32, label: &str) -> Result<usize, String> {
    let pixels = validate_dimensions(width, height, label)?;
    usize::try_from(pixels)
        .ok()
        .and_then(|pixels| pixels.checked_mul(BYTES_PER_PIXEL))
        .ok_or_else(|| format!("{label} byte size overflowed usize"))
}

const PNG_DECODER_LIMIT_BYTES: usize =
    MAX_PIXELS as usize * BYTES_PER_PIXEL + MAX_AXIS as usize * BYTES_PER_PIXEL + 1024;

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

static CRC32_TABLE: [u32; 256] = crc32_table();

fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    for byte in bytes {
        crc = (crc >> 8) ^ CRC32_TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize];
    }
    crc
}

fn validate_png_chunk_crcs(input: &[u8]) -> Result<(), String> {
    const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if input.len() < PNG_SIGNATURE.len() || &input[..PNG_SIGNATURE.len()] != PNG_SIGNATURE {
        return Err("png signature is invalid".to_string());
    }

    let mut offset = PNG_SIGNATURE.len();
    while offset < input.len() {
        if input.len() - offset < 12 {
            return Err("png chunk header is truncated".to_string());
        }
        let length = u32::from_be_bytes([
            input[offset],
            input[offset + 1],
            input[offset + 2],
            input[offset + 3],
        ]) as usize;
        let chunk_type = &input[offset + 4..offset + 8];
        let data_start = offset + 8;
        let data_end = data_start
            .checked_add(length)
            .ok_or_else(|| "png chunk byte size overflowed usize".to_string())?;
        let crc_end = data_end
            .checked_add(4)
            .ok_or_else(|| "png chunk byte size overflowed usize".to_string())?;
        if crc_end > input.len() {
            return Err("png chunk data is truncated".to_string());
        }

        let mut crc = crc32_update(u32::MAX, chunk_type);
        crc = crc32_update(crc, &input[data_start..data_end]);
        crc = !crc;
        let stored = u32::from_be_bytes([
            input[data_end],
            input[data_end + 1],
            input[data_end + 2],
            input[data_end + 3],
        ]);
        if crc != stored {
            return Err(format!(
                "png chunk {} CRC mismatch",
                String::from_utf8_lossy(chunk_type)
            ));
        }

        offset = crc_end;
        if chunk_type == b"IEND" {
            if offset != input.len() {
                return Err("png has trailing bytes after IEND".to_string());
            }
            return Ok(());
        }
    }
    Err("png IEND chunk is missing".to_string())
}

fn is_srgb_chromaticities(chromaticities: png::SourceChromaticities) -> bool {
    chromaticities.white.0.into_scaled() == 31_270
        && chromaticities.white.1.into_scaled() == 32_900
        && chromaticities.red.0.into_scaled() == 64_000
        && chromaticities.red.1.into_scaled() == 33_000
        && chromaticities.green.0.into_scaled() == 30_000
        && chromaticities.green.1.into_scaled() == 60_000
        && chromaticities.blue.0.into_scaled() == 15_000
        && chromaticities.blue.1.into_scaled() == 6_000
}

fn validate_png_color_space(info: &png::Info<'_>) -> Result<(), String> {
    if let Some(cicp) = info.coding_independent_code_points {
        let srgb_cicp = cicp.color_primaries == 1
            && cicp.transfer_function == 13
            && cicp.matrix_coefficients == 0
            && cicp.is_video_full_range_image;
        return if srgb_cicp {
            Ok(())
        } else {
            Err("png cICP color space is not sRGB".to_string())
        };
    }
    if info.icc_profile.is_some() {
        return Err("png ICC color profiles are unsupported".to_string());
    }
    if info.srgb.is_some() {
        return Ok(());
    }
    if let Some(gamma) = info.gama_chunk {
        if gamma.into_scaled() != 45_455 {
            return Err("png gAMA color space is not sRGB".to_string());
        }
    }
    if let Some(chromaticities) = info.chrm_chunk {
        if !is_srgb_chromaticities(chromaticities) {
            return Err("png cHRM color space is not sRGB".to_string());
        }
    }
    Ok(())
}

fn validate_png_output(output: &OutputInfo, width: u32, height: u32) -> Result<(), String> {
    if output.width != width || output.height != height {
        return Err(format!(
            "png output dimensions {}x{} do not match header {width}x{height}",
            output.width, output.height
        ));
    }
    if output.bit_depth != BitDepth::Eight {
        return Err("png output bit depth is not 8".to_string());
    }
    let expected_line_size = width as usize * output.color_type.samples();
    if output.line_size != expected_line_size {
        return Err(format!(
            "png output line size {} does not match expected {expected_line_size}",
            output.line_size
        ));
    }
    Ok(())
}

fn expand_png_output(decoded: &[u8], output: &OutputInfo, frame: &mut Frame) -> Result<(), String> {
    validate_png_output(output, frame.width(), frame.height())?;
    let height = output.height as usize;
    let needed = output
        .line_size
        .checked_mul(height)
        .ok_or_else(|| "png output byte size overflowed usize".to_string())?;
    if decoded.len() < needed {
        return Err(format!(
            "png output byte length {} is shorter than expected {needed}",
            decoded.len()
        ));
    }
    let decoded = &decoded[..needed];
    let target = frame.bytes_mut();
    match output.color_type {
        ColorType::Rgba => target.copy_from_slice(decoded),
        ColorType::Rgb => {
            for (source, target) in decoded
                .as_chunks::<3>()
                .0
                .iter()
                .zip(target.as_chunks_mut::<4>().0.iter_mut())
            {
                target[..3].copy_from_slice(source);
                target[3] = 255;
            }
        }
        ColorType::GrayscaleAlpha => {
            for (source, target) in decoded
                .as_chunks::<2>()
                .0
                .iter()
                .zip(target.as_chunks_mut::<4>().0.iter_mut())
            {
                target[0] = source[0];
                target[1] = source[0];
                target[2] = source[0];
                target[3] = source[1];
            }
        }
        ColorType::Grayscale => {
            for (source, target) in decoded.iter().zip(target.as_chunks_mut::<4>().0.iter_mut()) {
                target[0] = *source;
                target[1] = *source;
                target[2] = *source;
                target[3] = 255;
            }
        }
        ColorType::Indexed => {
            return Err("png output color type indexed is unsupported".to_string());
        }
    }
    Ok(())
}

fn validate_project_asset_path(source: &str) -> Result<(), String> {
    if source.is_empty() {
        return Err("asset path must not be empty".to_string());
    }
    if source.starts_with('/') || source.starts_with('\\') {
        return Err("asset path must be relative to the project root".to_string());
    }
    if source.contains('\\') {
        return Err("asset path must use portable '/' separators".to_string());
    }
    if source.contains(':') {
        return Err("asset URLs and drive-qualified paths are unsupported".to_string());
    }
    if source.chars().any(char::is_control) {
        return Err("asset path must not contain control characters".to_string());
    }
    for component in source.split('/') {
        if component.is_empty() {
            return Err("asset path must not contain empty components".to_string());
        }
        if component == "." {
            return Err("asset path must not contain '.' components".to_string());
        }
        if component == ".." {
            return Err("asset path must not escape the project root".to_string());
        }
    }
    Ok(())
}

/// Project-rooted decoded-image cache.
///
/// Asset sources use the same portable relative-path rules as v1 scene image
/// nodes. Resolved files are canonicalized and must remain underneath the
/// canonical project root, including after symlinks are resolved. Cache keys
/// are validated portable source paths, so repeated references to one asset share
/// one decoded frame allocation and remain stable after decoding.
pub struct ImageAssetCache {
    root: PathBuf,
    decoded: HashMap<String, Arc<Frame>>,
}

impl ImageAssetCache {
    /// Create a cache for an existing project-root directory.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|err| format!("project root canonicalization failed: {err}"))?;
        if !root.is_dir() {
            return Err("project root must be a directory".to_string());
        }
        Ok(ImageAssetCache {
            root,
            decoded: HashMap::new(),
        })
    }

    /// Canonical project root used by this cache.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Validate and resolve a portable project-relative asset path.
    ///
    /// The target must already exist. Canonicalization is deliberate: a
    /// symlink inside the project may point at another in-project asset, but
    /// never at a file outside the root.
    pub fn resolve_asset_path(&self, source: &str) -> Result<PathBuf, String> {
        validate_project_asset_path(source)?;
        let joined = self.root.join(source);
        let resolved = joined
            .canonicalize()
            .map_err(|err| format!("asset path {source:?} canonicalization failed: {err}"))?;
        if !resolved.starts_with(&self.root) {
            return Err(format!(
                "asset path {source:?} escapes the project root through a symlink"
            ));
        }
        if !resolved.is_file() {
            return Err(format!("asset path {source:?} is not a file"));
        }
        Ok(resolved)
    }

    /// Decode a PNG asset once and return the shared cached frame.
    ///
    /// Decode errors are not cached, so replacing a malformed asset and
    /// retrying can succeed. Successful decodes intentionally remain stable
    /// for the lifetime of the cache even if the file later changes.
    pub fn decode_png_cached(&mut self, source: &str) -> Result<Arc<Frame>, String> {
        validate_project_asset_path(source)?;
        if let Some(frame) = self.decoded.get(source) {
            return Ok(Arc::clone(frame));
        }
        let path = self.resolve_asset_path(source)?;
        let bytes = std::fs::read(&path)
            .map_err(|err| format!("asset path {source:?} read failed: {err}"))?;
        let frame = decode_png_rgba(&bytes)
            .map_err(|err| format!("asset path {source:?} decode failed: {err}"))?;
        let frame = Arc::new(frame);
        self.decoded.insert(source.to_string(), Arc::clone(&frame));
        Ok(frame)
    }

    /// Number of successfully decoded assets currently cached.
    pub fn cached_len(&self) -> usize {
        self.decoded.len()
    }
}

fn scaled_asset_fingerprint(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    hasher.write_u64(bytes.len() as u64);
    hasher.write(bytes);
    hasher.finish()
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct ScaledAssetKey {
    source: String,
    output_width: u32,
    output_height: u32,
    asset_fingerprint: u64,
}

struct ScaledAssetEntry {
    pixels: Arc<[u8]>,
    byte_len: usize,
    last_used: u64,
}

/// Project-rooted, byte-limited least-recently-used cache for scaled PNG pixels.
///
/// Every request validates the same portable source path rules as
/// [`ImageAssetCache`] and reads the current asset bytes before reuse. The
/// cache key includes the exact output dimensions and a process-local content
/// fingerprint, so replacing a same-name asset misses rather than reusing
/// pixels from the old bytes. Decode and scale errors are not cached. Entries
/// that cannot fit in the configured byte budget are returned once but not
/// retained. The fingerprint is a cache identity, not a cryptographic proof;
/// callers requiring cryptographic integrity must validate assets separately.
pub struct ScaledImageCache {
    assets: ImageAssetCache,
    max_scaled_bytes: usize,
    scaled: HashMap<ScaledAssetKey, ScaledAssetEntry>,
    total_scaled_bytes: usize,
    use_clock: u64,
}

impl ScaledImageCache {
    /// Create a scaled-image cache rooted at an existing project directory.
    ///
    /// `max_scaled_bytes` is a hard cap for retained scaled RGBA pixels. A zero
    /// cap disables retention while still decoding and scaling each request.
    pub fn new(root: impl AsRef<Path>, max_scaled_bytes: usize) -> Result<Self, String> {
        Ok(ScaledImageCache {
            assets: ImageAssetCache::new(root)?,
            max_scaled_bytes,
            scaled: HashMap::new(),
            total_scaled_bytes: 0,
            use_clock: 0,
        })
    }

    /// Canonical project root used by this cache.
    pub fn root(&self) -> &Path {
        self.assets.root()
    }

    /// Maximum scaled RGBA bytes this cache may retain.
    pub fn max_scaled_bytes(&self) -> usize {
        self.max_scaled_bytes
    }

    /// Number of scaled variants currently retained.
    pub fn cached_len(&self) -> usize {
        self.scaled.len()
    }

    /// Exact scaled RGBA bytes currently retained.
    pub fn cached_bytes(&self) -> usize {
        self.total_scaled_bytes
    }

    fn tick(&mut self) -> u64 {
        self.use_clock = self.use_clock.wrapping_add(1);
        self.use_clock
    }

    fn remove_stale_source_entries(&mut self, source: &str, current_fingerprint: u64) {
        let stale: Vec<ScaledAssetKey> = self
            .scaled
            .keys()
            .filter(|key| key.source == source && key.asset_fingerprint != current_fingerprint)
            .cloned()
            .collect();
        for key in stale {
            if let Some(entry) = self.scaled.remove(&key) {
                self.total_scaled_bytes -= entry.byte_len;
            }
        }
    }

    fn evict_oldest(&mut self) -> bool {
        let Some(oldest) = self
            .scaled
            .iter()
            .min_by_key(|(_, entry)| entry.last_used)
            .map(|(key, _)| key.clone())
        else {
            return false;
        };
        if let Some(entry) = self.scaled.remove(&oldest) {
            self.total_scaled_bytes -= entry.byte_len;
        }
        true
    }

    /// Decode and scale a project-relative PNG, reusing an exact scaled variant.
    ///
    /// The returned bytes are tightly packed straight RGBA8 in row-major order
    /// and have length `output_width * output_height * 4`. Repeated requests
    /// for unchanged bytes and dimensions share one immutable allocation until
    /// eviction. The output dimensions are validated before filesystem I/O or
    /// allocation. Replacing an asset invalidates all retained scaled variants
    /// of its old bytes, including sizes other than the current request.
    pub fn scaled_png_cached(
        &mut self,
        source: &str,
        output_width: u32,
        output_height: u32,
    ) -> Result<Arc<[u8]>, String> {
        validate_project_asset_path(source)?;
        rgba_len(output_width, output_height, "scaled output")?;
        let path = self.assets.resolve_asset_path(source)?;
        let bytes = std::fs::read(&path)
            .map_err(|err| format!("asset path {source:?} read failed: {err}"))?;
        let asset_fingerprint = scaled_asset_fingerprint(&bytes);
        self.remove_stale_source_entries(source, asset_fingerprint);

        let key = ScaledAssetKey {
            source: source.to_string(),
            output_width,
            output_height,
            asset_fingerprint,
        };
        let used = self.tick();
        if let Some(entry) = self.scaled.get_mut(&key) {
            entry.last_used = used;
            return Ok(Arc::clone(&entry.pixels));
        }

        let frame = decode_png_rgba(&bytes)
            .map_err(|err| format!("asset path {source:?} decode failed: {err}"))?;
        let scaled = scale_nearest_rgba(
            frame.bytes(),
            frame.width(),
            frame.height(),
            output_width,
            output_height,
        )
        .map_err(|err| format!("asset path {source:?} scale failed: {err}"))?;
        let byte_len = scaled.len();
        let pixels: Arc<[u8]> = Arc::from(scaled);

        if byte_len <= self.max_scaled_bytes {
            while self.total_scaled_bytes > self.max_scaled_bytes.saturating_sub(byte_len)
                && self.evict_oldest()
            {}
            self.scaled.insert(
                key,
                ScaledAssetEntry {
                    pixels: Arc::clone(&pixels),
                    byte_len,
                    last_used: used,
                },
            );
            self.total_scaled_bytes += byte_len;
        }
        debug_assert!(self.total_scaled_bytes <= self.max_scaled_bytes);
        Ok(pixels)
    }
}

/// Decode a non-animated PNG asset into a bounded tightly packed RGBA8 frame.
///
/// Dimensions are checked against the canvas axis and pixel-count limits before
/// allocating frame storage. The decoder normalizes palette, low-bit-depth and
/// 16-bit inputs to eight bits per channel, expands missing alpha to opaque,
/// and converts grayscale outputs to RGB. Malformed input returns an error
/// naming the PNG field or decoding stage rather than panicking. Explicit non-sRGB
/// color metadata is rejected instead of being misinterpreted as sRGB.
pub fn decode_png_rgba(input: &[u8]) -> Result<Frame, String> {
    if input.is_empty() {
        return Err("png input is empty".to_string());
    }
    validate_png_chunk_crcs(input)?;

    let mut decoder = Decoder::new_with_limits(
        Cursor::new(input),
        Limits {
            bytes: PNG_DECODER_LIMIT_BYTES,
        },
    );
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let (width, height) = decoder
        .read_header_info()
        .map_err(|err| format!("png header: {err}"))?
        .size();
    validate_dimensions(width, height, "png")?;

    let mut reader = decoder
        .read_info()
        .map_err(|err| format!("png metadata: {err}"))?;
    if reader.info().animation_control().is_some() {
        return Err("png animation is unsupported".to_string());
    }
    validate_png_color_space(reader.info())?;

    let (color_type, bit_depth) = reader.output_color_type();
    if bit_depth != BitDepth::Eight {
        return Err("png output bit depth is not 8".to_string());
    }
    let output_len = reader
        .output_buffer_size()
        .ok_or_else(|| "png output byte size overflowed usize".to_string())?;
    let mut frame = Frame::new(width, height).map_err(|err| format!("png frame: {err}"))?;

    if color_type == ColorType::Rgba && output_len == frame.bytes().len() {
        let output = reader
            .next_frame(frame.bytes_mut())
            .map_err(|err| format!("png image data: {err}"))?;
        validate_png_output(&output, width, height)?;
    } else {
        let mut decoded = Vec::new();
        decoded
            .try_reserve_exact(output_len)
            .map_err(|err| format!("png output allocation failed for {output_len} bytes: {err}"))?;
        decoded.resize(output_len, 0);
        let output = reader
            .next_frame(&mut decoded)
            .map_err(|err| format!("png image data: {err}"))?;
        expand_png_output(&decoded, &output, &mut frame)?;
    }
    reader
        .finish()
        .map_err(|err| format!("png trailer: {err}"))?;
    Ok(frame)
}

/// Scale tightly packed RGBA8 pixels with nearest-neighbor sampling.
///
/// The source length must exactly match `source_width * source_height * 4`.
/// Output dimensions are bounded by the same axis and pixel-count limits as a
/// canvas frame. Errors name the failing dimension or byte-length field and do
/// not panic for malformed inputs.
pub fn scale_nearest_rgba(
    source: &[u8],
    source_width: u32,
    source_height: u32,
    output_width: u32,
    output_height: u32,
) -> Result<Vec<u8>, String> {
    let source_len = rgba_len(source_width, source_height, "source")?;
    if source.len() != source_len {
        return Err(format!(
            "source byte length {} does not match expected {source_len}",
            source.len()
        ));
    }
    let output_len = rgba_len(output_width, output_height, "output")?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(output_len)
        .map_err(|err| format!("output allocation failed for {output_len} bytes: {err}"))?;
    output.resize(output_len, 0);

    for output_y in 0..output_height {
        let source_y = (((u64::from(output_y) * 2 + 1) * u64::from(source_height))
            / (2 * u64::from(output_height))) as u32;
        for output_x in 0..output_width {
            let source_x = (((u64::from(output_x) * 2 + 1) * u64::from(source_width))
                / (2 * u64::from(output_width))) as u32;
            let source_index =
                (source_y as usize * source_width as usize + source_x as usize) * BYTES_PER_PIXEL;
            let output_index =
                (output_y as usize * output_width as usize + output_x as usize) * BYTES_PER_PIXEL;
            output[output_index..output_index + BYTES_PER_PIXEL]
                .copy_from_slice(&source[source_index..source_index + BYTES_PER_PIXEL]);
        }
    }
    Ok(output)
}

/// RGBA pixels produced by bounded preview downsampling.
///
/// Bytes are tightly packed straight RGBA8 in row-major order and always have
/// length `width * height * 4`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviewImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl PreviewImage {
    /// Preview width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Preview height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Tightly packed straight RGBA8 preview bytes in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

fn preview_dimensions(
    source_width: u32,
    source_height: u32,
    max_width: u32,
    max_height: u32,
) -> Result<(u32, u32), String> {
    validate_dimensions(source_width, source_height, "source")?;
    validate_dimensions(max_width, max_height, "preview bound")?;
    if source_width <= max_width && source_height <= max_height {
        return Ok((source_width, source_height));
    }

    let source_width64 = u64::from(source_width);
    let source_height64 = u64::from(source_height);
    let max_width64 = u64::from(max_width);
    let max_height64 = u64::from(max_height);
    let (width, height) = if max_width64 * source_height64 <= max_height64 * source_width64 {
        (
            max_width64,
            (max_width64 * source_height64 / source_width64).max(1),
        )
    } else {
        (
            (max_height64 * source_width64 / source_height64).max(1),
            max_height64,
        )
    };
    debug_assert!(width <= max_width64);
    debug_assert!(height <= max_height64);
    Ok((width as u32, height as u32))
}

fn rounded_ratio_u8(sum: u128, denominator: u128) -> u8 {
    debug_assert!(denominator > 0);
    let rounded = (sum + denominator / 2) / denominator;
    debug_assert!(rounded <= u128::from(u8::MAX));
    rounded as u8
}

/// Downsample tightly packed RGBA8 pixels into a bounded aspect-preserving preview.
///
/// The result never upscales: when the source already fits inside
/// `max_width` and `max_height`, its dimensions and bytes are copied unchanged.
/// Otherwise the largest integer-sized rectangle with the source aspect ratio
/// that fits inside those bounds is used; fractional dimensions round down,
/// except that a valid non-empty input always produces at least one pixel on
/// each axis. The bounds and output use the same axis and pixel-count limits
/// as canvas frames, and allocation happens only after all dimensions and the
/// exact source byte length are validated.
///
/// Filtering is exact area-weighted box filtering in premultiplied alpha. Each
/// output pixel covers the corresponding fractional source rectangle, including
/// partial edge coverage. Alpha is the coverage-weighted mean rounded to the
/// nearest integer, with exact halves rounded up. Color channels are first
/// coverage-and-alpha weighted, then unpremultiplied by the same alpha weight
/// and rounded with the same rule. When filtering emits alpha zero, the whole
/// output pixel is canonical transparent black `[0, 0, 0, 0]`, even when a
/// small nonzero alpha weight rounded down to zero. Colors from fully
/// transparent input pixels cannot bleed into transparent edges. This
/// canonicalization applies only to actual filtering: the validated no-resize
/// path copies input bytes exactly, including color channels whose alpha is zero.
pub fn downsample_preview_rgba(
    source: &[u8],
    source_width: u32,
    source_height: u32,
    max_width: u32,
    max_height: u32,
) -> Result<PreviewImage, String> {
    let source_len = rgba_len(source_width, source_height, "source")?;
    if source.len() != source_len {
        return Err(format!(
            "source byte length {} does not match expected {source_len}",
            source.len()
        ));
    }
    rgba_len(max_width, max_height, "preview bound")?;
    let (output_width, output_height) =
        preview_dimensions(source_width, source_height, max_width, max_height)?;
    if output_width == source_width && output_height == source_height {
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(source.len()).map_err(|err| {
            format!(
                "preview copy allocation failed for {} bytes: {err}",
                source.len()
            )
        })?;
        pixels.extend_from_slice(source);
        return Ok(PreviewImage {
            width: output_width,
            height: output_height,
            pixels,
        });
    }
    let output_len = rgba_len(output_width, output_height, "preview output")?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(output_len)
        .map_err(|err| format!("preview output allocation failed for {output_len} bytes: {err}"))?;
    output.resize(output_len, 0);

    let source_width64 = u64::from(source_width);
    let source_height64 = u64::from(source_height);
    let output_width64 = u64::from(output_width);
    let output_height64 = u64::from(output_height);
    let total_area_weight = u128::from(source_width64) * u128::from(source_height64);

    for output_y in 0..output_height {
        let y0 = u64::from(output_y) * source_height64;
        let y1 = u64::from(output_y + 1) * source_height64;
        let source_y_start = y0 / output_height64;
        let source_y_end = (y1 - 1) / output_height64;
        for output_x in 0..output_width {
            let x0 = u64::from(output_x) * source_width64;
            let x1 = u64::from(output_x + 1) * source_width64;
            let source_x_start = x0 / output_width64;
            let source_x_end = (x1 - 1) / output_width64;

            let mut coverage_sum = 0u128;
            let mut alpha_sum = 0u128;
            let mut color_sums = [0u128; 3];
            for source_y in source_y_start..=source_y_end {
                let y_weight = u64::min(y1, (source_y + 1) * output_height64)
                    - u64::max(y0, source_y * output_height64);
                for source_x in source_x_start..=source_x_end {
                    let x_weight = u64::min(x1, (source_x + 1) * output_width64)
                        - u64::max(x0, source_x * output_width64);
                    let weight = u128::from(x_weight) * u128::from(y_weight);
                    let pixel_index = (source_y as usize * source_width as usize
                        + source_x as usize)
                        * BYTES_PER_PIXEL;
                    let pixel = &source[pixel_index..pixel_index + BYTES_PER_PIXEL];
                    let alpha_weight = weight * u128::from(pixel[3]);
                    coverage_sum += weight;
                    alpha_sum += alpha_weight;
                    for channel in 0..3 {
                        color_sums[channel] += alpha_weight * u128::from(pixel[channel]);
                    }
                }
            }
            debug_assert_eq!(coverage_sum, total_area_weight);

            let output_index =
                (output_y as usize * output_width as usize + output_x as usize) * BYTES_PER_PIXEL;
            let alpha = rounded_ratio_u8(alpha_sum, total_area_weight);
            output[output_index + 3] = alpha;
            if alpha != 0 {
                for channel in 0..3 {
                    output[output_index + channel] =
                        rounded_ratio_u8(color_sums[channel], alpha_sum);
                }
            }
        }
    }

    Ok(PreviewImage {
        width: output_width,
        height: output_height,
        pixels: output,
    })
}

/// Compute a centered aspect-preserving fit inside a non-empty target.
///
/// Integer dimensions are rounded down when necessary so the result never
/// exceeds the target. Extremely wide or tall sources still receive at least
/// one pixel on their constrained axis when both source and target are valid.
pub fn aspect_fit(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
) -> Result<Fit, String> {
    validate_dimensions(source_width, source_height, "source")?;
    validate_dimensions(target_width, target_height, "target")?;

    let source_width = u64::from(source_width);
    let source_height = u64::from(source_height);
    let target_width = u64::from(target_width);
    let target_height = u64::from(target_height);

    let (width, height) = if target_width * source_height <= target_height * source_width {
        (
            target_width,
            (target_width * source_height / source_width).max(1),
        )
    } else {
        (
            (target_height * source_width / source_height).max(1),
            target_height,
        )
    };
    debug_assert!(width <= target_width);
    debug_assert!(height <= target_height);

    Ok(Fit {
        x: ((target_width - width) / 2) as u32,
        y: ((target_height - height) / 2) as u32,
        width: width as u32,
        height: height as u32,
    })
}
