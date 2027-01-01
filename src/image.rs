//! Bounded RGBA image scaling and aspect-preserving fit math.
//!
//! Scaling operates on tightly packed straight RGBA8 bytes in row-major order.
//! Nearest-neighbor sampling uses destination pixel centers. Aspect fitting
//! centers the largest integer-sized rectangle that fits inside the target
//! without exceeding either target axis.

use crate::canvas::{BYTES_PER_PIXEL, MAX_AXIS, MAX_PIXELS};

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
