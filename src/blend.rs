//! Straight RGBA source-over pixel composition.
//!
//! The blend lane owns exact pixel math for straight (non-premultiplied) RGBA
//! code values in the sRGB space. Composition uses source-over semantics and
//! rounds each output channel to the nearest integer. Fully transparent output
//! is canonical transparent black.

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
