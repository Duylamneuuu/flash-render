//! Color parsing and alpha representation conversion.
//!
//! The reference color representation for FLASH v1 is straight RGBA8 using
//! sRGB code values. Premultiplied conversion is provided for lanes that need
//! compositing intermediates; quantized semi-transparent round trips are not
//! guaranteed to be bit-exact, while opaque colors and canonical transparent
//! black round trip exactly.
//!
//! Linear-light conversion uses the standard sRGB transfer curve. Linear
//! values are normalized to `0.0..=1.0`; conversion back to RGBA8 rounds to
//! the nearest code value and validates the input range explicitly.

fn multiply_alpha(channel: u8, alpha: u8) -> u8 {
    ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8
}

/// Parse `#RRGGBB` or `#RRGGBBAA` into straight RGBA8.
///
/// The alpha byte defaults to opaque `255` for `#RRGGBB`. Errors name the
/// failing `hex` field and never panic for malformed input.
pub fn parse_hex(input: &str) -> Result<[u8; 4], String> {
    let Some(hex) = input.strip_prefix('#') else {
        return Err("hex color must start with '#'".to_string());
    };
    if hex.len() != 6 && hex.len() != 8 {
        return Err(format!(
            "hex color must contain 6 or 8 digits, got {}",
            hex.len()
        ));
    }
    if let Some((index, byte)) = hex
        .bytes()
        .enumerate()
        .find(|(_, byte)| !byte.is_ascii_hexdigit())
    {
        return Err(format!(
            "hex color contains invalid digit byte 0x{byte:02x} at index {index}"
        ));
    }

    let channel = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16);
    let red = channel(0).map_err(|err| format!("hex red channel is invalid: {err}"))?;
    let green = channel(2).map_err(|err| format!("hex green channel is invalid: {err}"))?;
    let blue = channel(4).map_err(|err| format!("hex blue channel is invalid: {err}"))?;
    let alpha = if hex.len() == 8 {
        channel(6).map_err(|err| format!("hex alpha channel is invalid: {err}"))?
    } else {
        255
    };
    Ok([red, green, blue, alpha])
}

/// Convert straight RGBA8 to premultiplied RGBA8, rounding to nearest integer.
///
/// Zero-alpha colors become canonical transparent black because their color
/// channels carry no visible information.
pub fn premultiply_alpha(straight: [u8; 4]) -> [u8; 4] {
    let [red, green, blue, alpha] = straight;
    if alpha == 0 {
        return [0, 0, 0, 0];
    }
    if alpha == 255 {
        return straight;
    }
    [
        multiply_alpha(red, alpha),
        multiply_alpha(green, alpha),
        multiply_alpha(blue, alpha),
        alpha,
    ]
}

/// Convert premultiplied RGBA8 back to straight RGBA8, rounding to nearest.
///
/// Returns an error when a color channel exceeds alpha, because that byte
/// pattern cannot represent a valid premultiplied color. Canonical transparent
/// black is the only accepted zero-alpha representation.
pub fn unpremultiply_alpha(premultiplied: [u8; 4]) -> Result<[u8; 4], String> {
    let [red, green, blue, alpha] = premultiplied;
    if alpha == 0 {
        if red != 0 || green != 0 || blue != 0 {
            return Err("premultiplied zero-alpha color must be transparent black".to_string());
        }
        return Ok([0, 0, 0, 0]);
    }
    if red > alpha || green > alpha || blue > alpha {
        return Err(format!(
            "premultiplied channel exceeds alpha {alpha}: [{red}, {green}, {blue}, {alpha}]"
        ));
    }
    let straighten =
        |channel: u8| ((u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha)) as u8;
    Ok([straighten(red), straighten(green), straighten(blue), alpha])
}

/// Normalized sRGB input where the decode transfer curve changes shape.
pub const SRGB_DECODE_THRESHOLD: f64 = 0.04045;
/// Normalized linear-light input where the encode transfer curve changes shape.
pub const SRGB_ENCODE_THRESHOLD: f64 = 0.0031308;

/// Convert one RGBA8 sRGB channel to normalized linear light.
///
/// This implements the standard sRGB decode curve: `c / 12.92` at or below
/// [`SRGB_DECODE_THRESHOLD`], otherwise `((c + 0.055) / 1.055)^2.4`.
/// The result is deterministic for a given input on the supported Rust target.
pub fn srgb_u8_to_linear(value: u8) -> f64 {
    let c = f64::from(value) / 255.0;
    if c <= SRGB_DECODE_THRESHOLD {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Convert one normalized linear-light channel back to an sRGB RGBA8 code.
///
/// Values must be finite and inside `0.0..=1.0`. The result is rounded to the
/// nearest integer code. Errors name the failing `linear` field instead of
/// panicking or clamping malformed input.
pub fn linear_to_srgb_u8(linear: f64) -> Result<u8, String> {
    if !linear.is_finite() {
        return Err("linear channel must be finite".to_string());
    }
    if !(0.0..=1.0).contains(&linear) {
        return Err(format!("linear channel {linear} is outside 0.0..=1.0"));
    }
    let srgb = if linear <= SRGB_ENCODE_THRESHOLD {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    Ok((srgb * 255.0).round() as u8)
}
