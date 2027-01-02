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
//!
//! Configurable color ramps interpolate RGB channels in linear light. Alpha is
//! coverage rather than an sRGB code value, so alpha interpolates linearly in
//! its own straight normalized representation.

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

/// Compute WCAG relative luminance for one sRGB RGB triple.
///
/// RGB channels are decoded into linear light with [`srgb_u8_to_linear`] and
/// combined as `0.2126 R + 0.7152 G + 0.0722 B`. The result is normalized to
/// `0.0..=1.0`.
pub fn relative_luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * srgb_u8_to_linear(rgb[0])
        + 0.7152 * srgb_u8_to_linear(rgb[1])
        + 0.0722 * srgb_u8_to_linear(rgb[2])
}

/// Measure the WCAG contrast ratio between two solid opaque RGBA8 colors.
///
/// The ratio is `(lighter + 0.05) / (darker + 0.05)`, so equal colors measure
/// `1.0` and black against white measures `21.0`. Any transparency is an
/// error rather than being composited speculatively: this function's contract
/// is limited to solid foreground/background pairs, and transparent input has
/// unknown rendered contrast without more scene-composition information.
pub fn contrast_ratio(foreground: [u8; 4], background: [u8; 4]) -> Result<f64, String> {
    for (name, color) in [("foreground", foreground), ("background", background)] {
        if color[3] != 255 {
            return Err(format!(
                "{name} alpha {} makes rendered contrast unknown; contrast requires solid opaque colors",
                color[3]
            ));
        }
    }
    let foreground_luminance = relative_luminance([foreground[0], foreground[1], foreground[2]]);
    let background_luminance = relative_luminance([background[0], background[1], background[2]]);
    let lighter = foreground_luminance.max(background_luminance);
    let darker = foreground_luminance.min(background_luminance);
    Ok((lighter + 0.05) / (darker + 0.05))
}

/// Sample a configurable straight RGBA8 color ramp at a normalized position.
///
/// Stops are `(position, color)` pairs. Positions must be finite, inside
/// `0.0..=1.0`, strictly increasing, and there must be at least two stops.
/// Finite sample positions outside the first/last stop are clamped so endpoint
/// colors reproduce exactly. RGB channels interpolate in linear light using
/// [`srgb_u8_to_linear`] and [`linear_to_srgb_u8`]; alpha interpolates linearly
/// as straight coverage and rounds to nearest.
pub fn sample_ramp(stops: &[(f64, [u8; 4])], position: f64) -> Result<[u8; 4], String> {
    if stops.len() < 2 {
        return Err(format!(
            "ramp stops must contain at least 2 stops, got {}",
            stops.len()
        ));
    }
    for (index, (stop_position, _)) in stops.iter().enumerate() {
        if !stop_position.is_finite() {
            return Err(format!(
                "ramp stop position at index {index} must be finite"
            ));
        }
        if !(0.0..=1.0).contains(stop_position) {
            return Err(format!(
                "ramp stop position {stop_position} at index {index} is outside 0.0..=1.0"
            ));
        }
        if index > 0 && *stop_position <= stops[index - 1].0 {
            return Err(format!(
                "ramp stop positions must strictly increase at index {index}: {} then {stop_position}",
                stops[index - 1].0
            ));
        }
    }
    if !position.is_finite() {
        return Err("ramp sample position must be finite".to_string());
    }

    let first = stops[0];
    let last = stops[stops.len() - 1];
    if position <= first.0 {
        return Ok(first.1);
    }
    if position >= last.0 {
        return Ok(last.1);
    }
    let index = stops
        .windows(2)
        .position(|window| position <= window[1].0)
        .expect("validated ramp position is inside a stop interval");
    let (start_position, start_color) = stops[index];
    let (end_position, end_color) = stops[index + 1];
    let amount = (position - start_position) / (end_position - start_position);

    let mut out = [0; 4];
    for channel in 0..3 {
        let start = srgb_u8_to_linear(start_color[channel]);
        let end = srgb_u8_to_linear(end_color[channel]);
        let mixed = (start + (end - start) * amount).clamp(0.0, 1.0);
        out[channel] = linear_to_srgb_u8(mixed)?;
    }
    let start_alpha = f64::from(start_color[3]);
    let end_alpha = f64::from(end_color[3]);
    out[3] = (start_alpha + (end_alpha - start_alpha) * amount).round() as u8;
    Ok(out)
}

/// Maximum number of intervals in a bounded ramp lookup table.
///
/// A table has `resolution + 1` four-byte entries, so this bound keeps one
/// table below 256 KiB plus ordinary vector overhead.
pub const MAX_RAMP_TABLE_RESOLUTION: usize = 65_536;

/// Bounded nearest-neighbor lookup table for repeated ramp sampling.
///
/// The table precomputes [`sample_ramp`] at uniformly spaced normalized
/// positions. Sampling clamps finite positions outside `0.0..=1.0` and selects
/// the nearest table entry; halfway positions select the upper entry. This is
/// deterministic and fast, but it is an approximation of scalar ramp sampling
/// between entries. Callers that need exact scalar values must use
/// [`sample_ramp`] directly. Endpoint entries reproduce the scalar endpoint
/// result exactly.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RampTable {
    resolution: usize,
    entries: Vec<[u8; 4]>,
}

impl RampTable {
    /// Build a table with `resolution` uniform intervals. Construction
    /// validates the ramp through [`sample_ramp`] and returns allocation
    /// failures as errors without aborting.
    pub fn new(stops: &[(f64, [u8; 4])], resolution: usize) -> Result<Self, String> {
        if resolution == 0 {
            return Err("ramp table resolution must be greater than zero".to_string());
        }
        if resolution > MAX_RAMP_TABLE_RESOLUTION {
            return Err(format!(
                "ramp table resolution {resolution} exceeds maximum {MAX_RAMP_TABLE_RESOLUTION}"
            ));
        }

        let len = resolution
            .checked_add(1)
            .ok_or_else(|| "ramp table entry count overflowed usize".to_string())?;
        let mut entries = Vec::new();
        entries
            .try_reserve_exact(len)
            .map_err(|err| format!("ramp table allocation failed for {len} entries: {err}"))?;
        for index in 0..len {
            let position = index as f64 / resolution as f64;
            entries.push(sample_ramp(stops, position)?);
        }
        Ok(RampTable {
            resolution,
            entries,
        })
    }

    /// Number of uniform intervals in this table.
    pub fn resolution(&self) -> usize {
        self.resolution
    }

    /// Precomputed entries at positions `index / resolution`.
    pub fn entries(&self) -> &[[u8; 4]] {
        &self.entries
    }

    /// Bytes occupied by the table entries, excluding vector overhead.
    pub fn table_bytes(&self) -> usize {
        self.entries.len() * 4
    }

    /// Sample the nearest precomputed entry. Non-finite positions are errors;
    /// finite positions outside `0.0..=1.0` clamp to the corresponding end.
    pub fn sample(&self, position: f64) -> Result<[u8; 4], String> {
        if !position.is_finite() {
            return Err("ramp table sample position must be finite".to_string());
        }
        let position = position.clamp(0.0, 1.0);
        let index = nearest_table_index(position, self.resolution);
        Ok(self.entries[index])
    }
}

fn nearest_table_index(position: f64, resolution: usize) -> usize {
    // `position` is finite and clamped to `0..=1`. Multiply its exact binary
    // rational value by the small integer resolution in `u128`, then round to
    // nearest with ties upward. This avoids choosing the wrong side when the
    // floating-point product or a midpoint division rounds onto the input.
    let bits = position.to_bits();
    let exponent_bits = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mantissa, exponent) = if exponent_bits == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exponent_bits - 1075)
    };
    if mantissa == 0 {
        return 0;
    }

    let numerator = u128::from(mantissa) * resolution as u128;
    let rounded = if exponent >= 0 {
        numerator.checked_shl(exponent as u32).unwrap_or(u128::MAX)
    } else {
        round_half_up_power_of_two(numerator, (-exponent) as u32)
    };
    rounded.min(resolution as u128) as usize
}

fn round_half_up_power_of_two(numerator: u128, shift: u32) -> u128 {
    if shift == 0 {
        return numerator;
    }
    if shift >= 128 {
        return 0;
    }
    let quotient = numerator >> shift;
    let remainder = numerator & ((1u128 << shift) - 1);
    let half = 1u128 << (shift - 1);
    if remainder >= half {
        quotient + 1
    } else {
        quotient
    }
}
