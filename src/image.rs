//! Bounded PNG decoding, RGBA image scaling, and aspect-preserving fit math.
//!
//! Scaling operates on tightly packed straight RGBA8 bytes in row-major order.
//! Nearest-neighbor sampling uses destination pixel centers. Aspect fitting
//! centers the largest integer-sized rectangle that fits inside the target
//! without exceeding either target axis.

use crate::canvas::{Frame, BYTES_PER_PIXEL, MAX_AXIS, MAX_PIXELS};
use png::{BitDepth, ColorType, Decoder, Limits, OutputInfo, Transformations};
use std::io::Cursor;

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

/// Decode a non-animated PNG asset into a bounded tightly packed RGBA8 frame.
///
/// Dimensions are checked against the canvas axis and pixel-count limits before
/// allocating frame storage. The decoder normalizes palette, low-bit-depth and
/// 16-bit inputs to eight bits per channel, expands missing alpha to opaque,
/// and converts grayscale outputs to RGB. Malformed input returns an error
/// naming the PNG field or decoding stage rather than panicking.
pub fn decode_png_rgba(input: &[u8]) -> Result<Frame, String> {
    if input.is_empty() {
        return Err("png input is empty".to_string());
    }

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
