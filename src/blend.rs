//! Straight RGBA source-over pixel composition.
//!
//! The blend lane owns exact pixel math for straight (non-premultiplied) RGBA
//! code values in the sRGB space. Composition uses source-over semantics and
//! rounds each output channel to the nearest integer. Fully transparent output
//! is canonical transparent black.
//!
//! Row composition clips a tightly packed source row against a tightly packed
//! destination row. A global opacity scales source alpha before the same
//! scalar source-over calculation is applied pixel by pixel, so byte output
//! remains directly comparable with [`over`].

/// Compose `src` over `dst` as straight RGBA8 pixels.
///
/// Both inputs and the result are `[r, g, b, a]` byte arrays. Arithmetic is
/// exact integer arithmetic over the quantized input values, then rounds to
/// the nearest integer. When the resulting alpha is zero, the color channels
/// are zeroed because transparent colors have no visible RGB value.
pub fn over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_alpha = u32::from(src[3]);
    let dst_alpha = u32::from(dst[3]);

    // In units of 1/(255*255), the exact source-over alpha is:
    // sa*255 + da*(255-sa). Multiplying the normalized value by 255 for a
    // byte result makes the final denominator 255.
    let alpha_numerator = src_alpha * 255 + dst_alpha * (255 - src_alpha);
    if alpha_numerator == 0 {
        return [0, 0, 0, 0];
    }
    let alpha = ((alpha_numerator + 127) / 255) as u8;

    // For each color channel, the exact straight-alpha source-over numerator
    // is cs*sa*255 + cd*da*(255-sa), and alpha_numerator is its denominator.
    // The common 255*255 scale cancels when color is un-premultiplied.
    let mut out = [0, 0, 0, alpha];
    for channel in 0..3 {
        let color_numerator = u32::from(src[channel]) * src_alpha * 255
            + u32::from(dst[channel]) * dst_alpha * (255 - src_alpha);
        out[channel] = ((color_numerator + alpha_numerator / 2) / alpha_numerator) as u8;
    }
    out
}

fn scale_opacity(alpha: u8, opacity: u8) -> u8 {
    ((u16::from(alpha) * u16::from(opacity) + 127) / 255) as u8
}

fn row_pixels(row: &[u8], field: &str) -> Result<usize, String> {
    if !row.len().is_multiple_of(4) {
        return Err(format!(
            "{field} row byte length {} is not a multiple of 4",
            row.len()
        ));
    }
    let pixels = row.len() / 4;
    if pixels > i32::MAX as usize {
        return Err(format!(
            "{field} row pixels {pixels} exceeds maximum i32::MAX"
        ));
    }
    Ok(pixels)
}

/// Composite a tightly packed RGBA source row over a destination row with
/// horizontal clipping and global opacity.
///
/// Both rows are straight RGBA8, four bytes per pixel. `destination_x` is the
/// destination pixel coordinate where source pixel zero would land; negative
/// values clip the source start and large positive values clip the source end.
/// `opacity` multiplies each source alpha using nearest-integer rounding
/// before calling [`over`]. Fully outside rows and empty rows are valid no-ops.
///
/// Returns the number of overlapping destination pixels processed. Errors name
/// malformed row-length fields and are returned before any bytes are written.
pub fn composite_row_clipped(
    destination: &mut [u8],
    destination_x: i32,
    source: &[u8],
    opacity: u8,
) -> Result<usize, String> {
    let destination_pixels = row_pixels(destination, "destination")?;
    let source_pixels = row_pixels(source, "source")?;
    if destination_pixels == 0 || source_pixels == 0 {
        return Ok(0);
    }

    let destination_x = i64::from(destination_x);
    let first = destination_x.max(0);
    let end = (destination_x + source_pixels as i64).min(destination_pixels as i64);
    if end <= first {
        return Ok(0);
    }

    for x in first..end {
        let source_x = usize::try_from(x - destination_x)
            .map_err(|_| "source clip calculation overflowed".to_string())?;
        let source_index = source_x * 4;
        let destination_index = usize::try_from(x)
            .map_err(|_| "destination clip calculation overflowed".to_string())?
            * 4;
        let mut src = [0; 4];
        src.copy_from_slice(&source[source_index..source_index + 4]);
        src[3] = scale_opacity(src[3], opacity);
        let mut dst = [0; 4];
        dst.copy_from_slice(&destination[destination_index..destination_index + 4]);
        let out = over(src, dst);
        destination[destination_index..destination_index + 4].copy_from_slice(&out);
    }
    Ok((end - first) as usize)
}
