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
//! remains directly comparable with scalar pixel composition.
//!
//! Multiply blending uses the standard separable multiply blend formula in
//! straight sRGB code space. Isolated group opacity is represented by applying
//! opacity once when the already-composited group is blended into its parent.
//!
//! Release-candidate cross-check policy: `tests/blend_reference_corpus.rs`
//! replays a fixed deterministic corpus against an independently written slow
//! exact-rational implementation. Production arithmetic and that reference
//! round the same exact mathematical values to the nearest integer, so the
//! documented tolerance for every corpus channel is zero RGBA code values.

#[inline]
fn over_opaque_destination_channel(src_color: u8, dst_color: u8, src_alpha: u8) -> u8 {
    let numerator = u32::from(src_color) * u32::from(src_alpha)
        + u32::from(dst_color) * u32::from(255 - src_alpha);
    ((numerator + 127) / 255) as u8
}

#[inline]
fn multiply_opaque_destination_channel(src_color: u8, dst_color: u8, src_alpha: u8) -> u8 {
    let numerator = u32::from(src_alpha) * u32::from(src_color) * u32::from(dst_color)
        + u32::from(255 - src_alpha) * u32::from(dst_color) * 255;
    ((numerator + 32_512) / 65_025) as u8
}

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
    if dst_alpha == 255 {
        return [
            over_opaque_destination_channel(src[0], dst[0], src[3]),
            over_opaque_destination_channel(src[1], dst[1], src[3]),
            over_opaque_destination_channel(src[2], dst[2], src[3]),
            255,
        ];
    }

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

/// Blend modes supported for row and group composition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlendMode {
    /// Standard source-over alpha composition.
    SourceOver,
    /// Separable multiply color blending composed with source-over alpha.
    Multiply,
}

/// Compose `src` over `dst` with multiply color blending.
///
/// This uses the standard separable blend-mode equation in straight sRGB code
/// space: the multiply result is visible inside both alphas, the source color
/// shows where the destination is transparent, and the destination color shows
/// where the source is transparent. Arithmetic uses exact `u64` intermediates
/// over quantized byte values and rounds each straight output channel to the
/// nearest integer. Zero output alpha is canonical transparent black.
pub fn multiply(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let src_alpha = u32::from(src[3]);
    let dst_alpha = u32::from(dst[3]);
    let alpha_numerator = src_alpha * 255 + dst_alpha * (255 - src_alpha);
    if alpha_numerator == 0 {
        return [0, 0, 0, 0];
    }
    let alpha = ((alpha_numerator + 127) / 255) as u8;
    if dst_alpha == 255 {
        return [
            multiply_opaque_destination_channel(src[0], dst[0], src[3]),
            multiply_opaque_destination_channel(src[1], dst[1], src[3]),
            multiply_opaque_destination_channel(src[2], dst[2], src[3]),
            255,
        ];
    }

    // With normalized straight colors, the premultiplied blended color is
    // as*ab*(cs*cb) + as*(1-ab)*cs + ab*(1-as)*cb. In units of 1/255^4
    // the numerator below is exact. Dividing by output alpha and multiplying
    // by 255 for a byte leaves denominator 255*alpha_numerator.
    let denominator = u64::from(alpha_numerator) * 255;
    let mut out = [0, 0, 0, alpha];
    for channel in 0..3 {
        let s = u64::from(src[channel]);
        let d = u64::from(dst[channel]);
        let sa = u64::from(src_alpha);
        let da = u64::from(dst_alpha);
        let color_numerator =
            sa * da * s * d + sa * (255 - da) * s * 255 + da * (255 - sa) * d * 255;
        out[channel] = ((color_numerator + denominator / 2) / denominator) as u8;
    }
    out
}

/// Compose `src` over `dst` with the selected blend mode.
pub fn blend(mode: BlendMode, src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    match mode {
        BlendMode::SourceOver => over(src, dst),
        BlendMode::Multiply => multiply(src, dst),
    }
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
    composite_row_mode_clipped(
        destination,
        destination_x,
        source,
        opacity,
        BlendMode::SourceOver,
    )
}

/// Composite a tightly packed RGBA source row with clipping, global opacity
/// and the selected blend mode.
///
/// This is the row-level form of isolated group compositing: child shapes are
/// first composited into the source row without group opacity, then this
/// function scales source alpha once and blends the row into its parent.
/// Passing [`BlendMode::SourceOver`] is exactly [`composite_row_clipped`].
pub fn composite_row_mode_clipped(
    destination: &mut [u8],
    destination_x: i32,
    source: &[u8],
    opacity: u8,
    mode: BlendMode,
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

    let first = usize::try_from(first)
        .map_err(|_| "destination clip calculation overflowed".to_string())?;
    let end =
        usize::try_from(end).map_err(|_| "destination clip calculation overflowed".to_string())?;
    let source_first = usize::try_from(first as i64 - destination_x)
        .map_err(|_| "source clip calculation overflowed".to_string())?;
    let pixels = end - first;
    let destination_start = first * 4;
    let destination_end = end * 4;
    let source_start = source_first * 4;
    let source_end = source_start + pixels * 4;
    composite_tile_row(
        &mut destination[destination_start..destination_end],
        &source[source_start..source_end],
        opacity,
        mode,
    )?;
    Ok(pixels)
}

fn exact_len(width: u32, height: u32, field: &str) -> Result<usize, String> {
    if width == 0 || height == 0 {
        return Err(format!("{field} tile dimensions must be greater than zero"));
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| format!("{field} tile pixels overflowed"))?;
    if pixels > i32::MAX as u64 {
        return Err(format!(
            "{field} tile pixels {pixels} exceeds maximum i32::MAX"
        ));
    }
    usize::try_from(pixels)
        .ok()
        .and_then(|p| p.checked_mul(4))
        .ok_or_else(|| format!("{field} tile byte size overflowed usize"))
}

fn validate_tile_bytes(
    destination: &[u8],
    source: &[u8],
    width: u32,
    height: u32,
) -> Result<usize, String> {
    let expected = exact_len(width, height, "tile")?;
    if destination.len() != expected {
        return Err(format!(
            "destination tile byte length {} does not equal expected {expected}",
            destination.len()
        ));
    }
    if source.len() != expected {
        return Err(format!(
            "source tile byte length {} does not equal expected {expected}",
            source.len()
        ));
    }
    Ok(expected)
}

fn transparent_destination_needs_canonical_black(dst: &[u8]) -> bool {
    dst[3] == 0 && (dst[0] != 0 || dst[1] != 0 || dst[2] != 0)
}

/// Composite one equally sized tightly packed tile row with transparent and
/// opaque fast paths.
///
/// The row fast paths preserve exact scalar semantics:
///
/// - a source pixel whose opacity-scaled alpha is zero writes nothing, except
///   that a non-canonical transparent destination pixel is zeroed just as the
///   scalar result would be;
/// - a fully opaque source pixel copies directly only for source-over with
///   full opacity;
/// - a visible source over a transparent destination copies source color with
///   its scaled alpha for every blend mode;
/// - all other pixels use [`blend`] exactly.
///
/// Both rows must have the same byte length, a multiple of four. Validation
/// errors are returned before any writes. Returns the number of row pixels.
pub fn composite_tile_row(
    destination: &mut [u8],
    source: &[u8],
    opacity: u8,
    mode: BlendMode,
) -> Result<usize, String> {
    let source_pixels = row_pixels(source, "source")?;
    row_pixels(destination, "destination")?;
    if destination.len() != source.len() {
        return Err(format!(
            "destination tile row byte length {} does not equal source byte length {}",
            destination.len(),
            source.len()
        ));
    }
    if source_pixels == 0 {
        return Ok(0);
    }

    if mode == BlendMode::SourceOver
        && opacity == 255
        && source
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255)
    {
        destination.copy_from_slice(source);
        return Ok(source_pixels);
    }

    for pixel in 0..source_pixels {
        let index = pixel * 4;
        let mut src = [0; 4];
        src.copy_from_slice(&source[index..index + 4]);
        src[3] = scale_opacity(src[3], opacity);
        let dst = &mut destination[index..index + 4];

        if src[3] == 0 {
            if transparent_destination_needs_canonical_black(dst) {
                dst.fill(0);
            }
            continue;
        }
        if mode == BlendMode::SourceOver && src[3] == 255 {
            dst.copy_from_slice(&src);
            continue;
        }
        if dst[3] == 0 {
            dst.copy_from_slice(&src);
            continue;
        }
        if dst[3] == 255 {
            match mode {
                BlendMode::SourceOver => {
                    dst[0] = over_opaque_destination_channel(src[0], dst[0], src[3]);
                    dst[1] = over_opaque_destination_channel(src[1], dst[1], src[3]);
                    dst[2] = over_opaque_destination_channel(src[2], dst[2], src[3]);
                }
                BlendMode::Multiply => {
                    dst[0] = multiply_opaque_destination_channel(src[0], dst[0], src[3]);
                    dst[1] = multiply_opaque_destination_channel(src[1], dst[1], src[3]);
                    dst[2] = multiply_opaque_destination_channel(src[2], dst[2], src[3]);
                }
            }
            continue;
        }

        let mut scalar_dst = [0; 4];
        scalar_dst.copy_from_slice(dst);
        let out = blend(mode, src, scalar_dst);
        dst.copy_from_slice(&out);
    }
    Ok(source_pixels)
}

/// Composite two equally sized tightly packed tiles row by row.
///
/// Dimensions are logical tile dimensions and both byte slices must exactly
/// match `width * height * 4`. Rows use [`composite_tile_row`], so transparent
/// and opaque fast paths are byte-equivalent to scalar composition across odd
/// tile widths and row boundaries. Validation errors are returned before any
/// writes. Returns the number of tile pixels processed.
pub fn composite_tile(
    destination: &mut [u8],
    source: &[u8],
    width: u32,
    height: u32,
    opacity: u8,
    mode: BlendMode,
) -> Result<usize, String> {
    validate_tile_bytes(destination, source, width, height)?;
    let row_len = width as usize * 4;
    for row in 0..height as usize {
        let start = row * row_len;
        let end = start + row_len;
        composite_tile_row(
            &mut destination[start..end],
            &source[start..end],
            opacity,
            mode,
        )?;
    }
    usize::try_from(u64::from(width) * u64::from(height))
        .map_err(|_| "tile pixel count overflowed usize".to_string())
}
