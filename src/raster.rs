//! Clipped shape coverage spans.
//!
//! The raster lane converts shapes into row-major horizontal spans. Every span
//! uses end-exclusive coordinates in the target viewport and rows are emitted
//! in ascending `y` order. Circle coverage is deterministic center sampling: a
//! pixel is covered when its center lies inside the circle.

use crate::blend;
use crate::canvas::{Frame, MAX_AXIS, MAX_PIXELS};
use crate::color;
use crate::geometry::Rect;
use crate::motion;
use crate::scene::Scene;

/// One horizontal run of covered pixels in a viewport row.
///
/// `x_end` is exclusive. A valid span always has `x_start < x_end` and all
/// coordinates inside the requested viewport.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Span {
    pub y: u32,
    pub x_start: u32,
    pub x_end: u32,
}

impl Span {
    /// Number of pixels in this end-exclusive span.
    pub fn len(&self) -> u32 {
        self.x_end - self.x_start
    }

    /// Whether the span contains no pixels.
    pub fn is_empty(&self) -> bool {
        self.x_start >= self.x_end
    }
}

fn validate_viewport(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Ok(());
    }
    if width > MAX_AXIS {
        return Err(format!("viewport width {width} exceeds maximum {MAX_AXIS}"));
    }
    if height > MAX_AXIS {
        return Err(format!(
            "viewport height {height} exceeds maximum {MAX_AXIS}"
        ));
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS {
        return Err(format!(
            "viewport pixels {pixels} exceeds maximum {MAX_PIXELS}"
        ));
    }
    Ok(())
}

/// Clip an end-exclusive rectangle to a viewport and emit one full-coverage
/// span per covered row.
///
/// Empty rectangles and empty viewports produce no spans. Viewport dimensions
/// use the same bounds as frame allocation so a later raster pass cannot emit
/// spans for a frame the canvas lane would reject.
pub fn rectangle_spans(
    rect: Rect,
    viewport_width: u32,
    viewport_height: u32,
) -> Result<Vec<Span>, String> {
    validate_viewport(viewport_width, viewport_height)?;
    let Some(clipped) = rect.intersect_viewport(viewport_width, viewport_height) else {
        return Ok(Vec::new());
    };

    let x_start = clipped.x as u32;
    let x_end = x_start + clipped.width;
    let mut spans = Vec::with_capacity(clipped.height as usize);
    for row in 0..clipped.height {
        spans.push(Span {
            y: clipped.y as u32 + row,
            x_start,
            x_end,
        });
    }
    Ok(spans)
}

fn covers_pixel(center_x: f64, center_y: f64, radius_squared: f64, x: u32, y: u32) -> bool {
    let dx = f64::from(x) + 0.5 - center_x;
    let dy = f64::from(y) + 0.5 - center_y;
    dx * dx + dy * dy <= radius_squared
}

/// Clip a circle to a viewport and emit one center-sampled coverage span per
/// covered row.
///
/// Pixel centers are sampled with top-left viewport coordinates and `+Y` down:
/// pixel `(x, y)` is covered when `(x + 0.5 - center_x)² +
/// (y + 0.5 - center_y)² <= radius²`. A zero radius and an offscreen circle
/// produce no spans. Negative, non-finite or NaN inputs are rejected rather
/// than silently producing implementation-defined clipping.
pub fn circle_spans(
    center_x: f64,
    center_y: f64,
    radius: f64,
    viewport_width: u32,
    viewport_height: u32,
) -> Result<Vec<Span>, String> {
    validate_viewport(viewport_width, viewport_height)?;
    if !center_x.is_finite() {
        return Err("circle center_x must be finite".to_string());
    }
    if !center_y.is_finite() {
        return Err("circle center_y must be finite".to_string());
    }
    if radius.is_nan() || radius < 0.0 {
        return Err("circle radius must be finite and non-negative".to_string());
    }
    if !radius.is_finite() {
        return Err("circle radius must be finite".to_string());
    }
    if radius == 0.0 || viewport_width == 0 || viewport_height == 0 {
        return Ok(Vec::new());
    }

    let radius_squared = radius * radius;
    if !radius_squared.is_finite() {
        return Err("circle radius is too large".to_string());
    }
    let mut spans = Vec::new();
    for y in 0..viewport_height {
        let nearest_x = (center_x - 0.5)
            .round()
            .clamp(0.0, f64::from(viewport_width - 1)) as u32;
        if !covers_pixel(center_x, center_y, radius_squared, nearest_x, y) {
            continue;
        }

        let mut low = 0;
        let mut high = nearest_x;
        while low < high {
            let mid = low + (high - low) / 2;
            if covers_pixel(center_x, center_y, radius_squared, mid, y) {
                high = mid;
            } else {
                low = mid + 1;
            }
        }
        let x_start = low;

        let mut low = nearest_x;
        let mut high = viewport_width - 1;
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if covers_pixel(center_x, center_y, radius_squared, mid, y) {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        let x_end = low + 1;
        spans.push(Span { y, x_start, x_end });
    }
    Ok(spans)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct BigUint {
    limbs: Vec<u64>,
}

impl BigUint {
    fn from_u128(value: u128) -> Self {
        let mut limbs = vec![value as u64, (value >> 64) as u64];
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        BigUint { limbs }
    }

    fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    fn shl(&self, shift: usize) -> Self {
        if self.is_zero() {
            return Self::from_u128(0);
        }
        let word_shift = shift / 64;
        let bit_shift = shift % 64;
        let mut limbs = vec![0; word_shift];
        let mut carry = 0_u64;
        for limb in &self.limbs {
            let shifted = (u128::from(*limb) << bit_shift) | u128::from(carry);
            limbs.push(shifted as u64);
            carry = (shifted >> 64) as u64;
        }
        if carry != 0 {
            limbs.push(carry);
        }
        BigUint { limbs }
    }

    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.limbs
            .len()
            .cmp(&other.limbs.len())
            .then_with(|| self.limbs.iter().rev().cmp(other.limbs.iter().rev()))
    }

    fn add(&self, other: &Self) -> Self {
        let len = self.limbs.len().max(other.limbs.len());
        let mut limbs = Vec::with_capacity(len + 1);
        let mut carry = 0_u64;
        for index in 0..len {
            let left = u128::from(*self.limbs.get(index).unwrap_or(&0));
            let right = u128::from(*other.limbs.get(index).unwrap_or(&0));
            let sum = left + right + u128::from(carry);
            limbs.push(sum as u64);
            carry = (sum >> 64) as u64;
        }
        if carry != 0 {
            limbs.push(carry);
        }
        BigUint { limbs }
    }

    fn sub(&self, other: &Self) -> Self {
        debug_assert!(self.cmp(other) != std::cmp::Ordering::Less);
        let mut limbs = Vec::with_capacity(self.limbs.len());
        let mut borrow = 0_u64;
        for (index, left) in self.limbs.iter().enumerate() {
            let right = *other.limbs.get(index).unwrap_or(&0);
            let (difference, first_borrow) = left.overflowing_sub(right);
            let (difference, second_borrow) = difference.overflowing_sub(borrow);
            limbs.push(difference);
            borrow = u64::from(first_borrow || second_borrow);
        }
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        BigUint { limbs }
    }

    fn shr(&self, shift: usize) -> Self {
        let word_shift = shift / 64;
        if word_shift >= self.limbs.len() {
            return Self::from_u128(0);
        }
        let bit_shift = shift % 64;
        let mut limbs = Vec::with_capacity(self.limbs.len() - word_shift);
        for source in word_shift..self.limbs.len() {
            let mut value = self.limbs[source] >> bit_shift;
            if bit_shift != 0 && source + 1 < self.limbs.len() {
                value |= self.limbs[source + 1] << (64 - bit_shift);
            }
            limbs.push(value);
        }
        while limbs.last() == Some(&0) {
            limbs.pop();
        }
        BigUint { limbs }
    }

    fn low_bits_nonzero(&self, bits: usize) -> bool {
        let full_words = bits / 64;
        if self.limbs.iter().take(full_words).any(|limb| *limb != 0) {
            return true;
        }
        let remainder_bits = bits % 64;
        if remainder_bits == 0 {
            return false;
        }
        self.limbs
            .get(full_words)
            .is_some_and(|limb| limb & ((1_u64 << remainder_bits) - 1) != 0)
    }

    fn div_rem_u32(&self, divisor: u32) -> (Self, u32) {
        let divisor = u128::from(divisor);
        let mut quotient = vec![0; self.limbs.len()];
        let mut remainder = 0_u128;
        for (index, limb) in self.limbs.iter().enumerate().rev() {
            remainder = (remainder << 64) | u128::from(*limb);
            quotient[index] = (remainder / divisor) as u64;
            remainder %= divisor;
        }
        while quotient.last() == Some(&0) {
            quotient.pop();
        }
        (BigUint { limbs: quotient }, remainder as u32)
    }

    fn as_u128(&self) -> Option<u128> {
        if self.limbs.len() > 2 {
            return None;
        }
        let low = u128::from(*self.limbs.first().unwrap_or(&0));
        let high = u128::from(*self.limbs.get(1).unwrap_or(&0));
        Some(low | (high << 64))
    }
}

fn binary_parts(value: f64) -> (i8, u128, i32) {
    let bits = value.to_bits();
    let sign = if value.is_sign_negative() { -1 } else { 1 };
    let exponent_bits = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, exponent) = if exponent_bits == 0 {
        (fraction, -1074)
    } else {
        ((1_u64 << 52) | fraction, exponent_bits - 1075)
    };
    if mantissa == 0 {
        (0, 0, 0)
    } else {
        (sign, u128::from(mantissa), exponent)
    }
}

fn weighted_term(value: f64, weight: u32) -> (i8, BigUint, i32) {
    let (sign, mantissa, exponent) = binary_parts(value);
    if sign == 0 || weight == 0 {
        return (0, BigUint::from_u128(0), exponent);
    }
    (
        sign,
        BigUint::from_u128(mantissa * u128::from(weight)),
        exponent,
    )
}

fn add_weighted_terms(first: (i8, BigUint, i32), second: (i8, BigUint, i32)) -> (i8, BigUint) {
    let minimum_exponent = first.2.min(second.2);
    let first_magnitude = first
        .1
        .shl(usize::try_from(first.2 - minimum_exponent).unwrap());
    let second_magnitude = second
        .1
        .shl(usize::try_from(second.2 - minimum_exponent).unwrap());
    if first.0 == 0 {
        return (second.0, second_magnitude);
    }
    if second.0 == 0 {
        return (first.0, first_magnitude);
    }
    if first.0 == second.0 {
        return (first.0, first_magnitude.add(&second_magnitude));
    }
    match first_magnitude.cmp(&second_magnitude) {
        std::cmp::Ordering::Greater => (first.0, first_magnitude.sub(&second_magnitude)),
        std::cmp::Ordering::Less => (second.0, second_magnitude.sub(&first_magnitude)),
        std::cmp::Ordering::Equal => (0, BigUint::from_u128(0)),
    }
}

fn exact_weighted_origin_floor(
    start_value: f64,
    end_value: f64,
    span: u32,
    elapsed: u32,
    frame: u32,
) -> Result<i32, String> {
    let first = weighted_term(start_value, span - elapsed);
    let second = weighted_term(end_value, elapsed);
    let minimum_exponent = first.2.min(second.2);
    let (sign, magnitude) = add_weighted_terms(first, second);
    if sign == 0 {
        return Ok(0);
    }
    let (quotient, exact) = if minimum_exponent >= 0 {
        let scaled = magnitude.shl(usize::try_from(minimum_exponent).unwrap());
        let (quotient, remainder) = scaled.div_rem_u32(span);
        (quotient, remainder == 0)
    } else {
        let fractional_bits = usize::try_from(-minimum_exponent).unwrap();
        let (quotient, remainder) = magnitude.div_rem_u32(span);
        let exact = remainder == 0 && !quotient.low_bits_nonzero(fractional_bits);
        (quotient.shr(fractional_bits), exact)
    };
    let quotient = quotient.as_u128().ok_or_else(|| {
        format!("rect origin track at frame {frame} outside i32 after rounding down")
    })?;
    if quotient > u128::from(1_u32 << 31) {
        return Err(format!(
            "rect origin track at frame {frame} outside i32 after rounding down"
        ));
    }
    let quotient = quotient as i64;
    let floored = if sign > 0 {
        quotient
    } else if exact {
        -quotient
    } else {
        -quotient - 1
    };
    i32::try_from(floored)
        .map_err(|_| format!("rect origin track at frame {frame} outside i32 after rounding down"))
}

fn snap_rect_origin_exact_track(keys: &[(u32, f64)], frame: u32) -> Result<i32, String> {
    // Reuse the motion lane's track validation, then compute the interior floor
    // from exact binary-rational endpoint arithmetic rather than trusting the
    // rounded f64 sample near a pixel boundary.
    motion::sample(keys, frame)?;
    if frame <= keys[0].0 {
        return motion::snap_rect_origin(keys[0].1);
    }
    if frame >= keys[keys.len() - 1].0 {
        return motion::snap_rect_origin(keys[keys.len() - 1].1);
    }
    if let Some((_, value)) = keys.iter().find(|(key_frame, _)| *key_frame == frame) {
        return motion::snap_rect_origin(*value);
    }

    let next = keys
        .iter()
        .position(|(key_frame, _)| frame < *key_frame)
        .expect("frame is inside the key span");
    let (start_frame, start_value) = keys[next - 1];
    let (end_frame, end_value) = keys[next];
    exact_weighted_origin_floor(
        start_value,
        end_value,
        end_frame - start_frame,
        frame - start_frame,
        frame,
    )
}

fn animated_value(
    base: f64,
    keys: Option<&crate::scene::Keyframes>,
    frame: u32,
) -> Result<f64, String> {
    match keys {
        Some(track) => motion::sample(track, frame),
        None => Ok(base),
    }
}

fn animated_origin(
    base: f64,
    keys: Option<&crate::scene::Keyframes>,
    frame: u32,
) -> Result<i32, String> {
    match keys {
        Some(track) => snap_rect_origin_exact_track(track, frame),
        None => motion::snap_rect_origin(base),
    }
}

fn snap_rect_extent(value: f64, path: &str) -> Result<u32, String> {
    if !value.is_finite() {
        return Err(format!("{path}: rectangle extent must be finite"));
    }
    if value < 0.0 {
        return Err(format!("{path}: rectangle extent must be non-negative"));
    }
    let floored = value.floor();
    if floored > f64::from(u32::MAX) {
        return Err(format!(
            "{path}: rectangle extent {value} exceeds u32 after rounding down"
        ));
    }
    Ok(floored as u32)
}

/// Render one validated v1 scene frame as straight RGBA8.
///
/// The frame is initialized to the scene background, then rectangle nodes are
/// painted in scene painter order with source-over composition. Animated `x`
/// and `y` origins are sampled at the zero-based frame index and snapped by
/// rounding down as required by the cross-lane contract. Animated `width` and
/// `height` use the same floor-to-grid assumption because the v1 geometry
/// contract stores integer end-exclusive rectangles; fractional coverage is
/// outside this card's scope. Out-of-range frame indexes, malformed colors,
/// non-finite geometry and values outside the integer rectangle representation
/// are explicit errors naming their field path.
pub fn render_frame(scene: &Scene, index: u32) -> Result<Frame, String> {
    let clock = motion::FrameClock::new(scene.fps, scene.frames)
        .map_err(|err| format!("scene timing: {err}"))?;
    clock
        .validate_frame(index)
        .map_err(|err| format!("frame index: {err}"))?;

    let background =
        color::parse_hex(&scene.background).map_err(|err| format!("background: {err}"))?;
    let mut frame = Frame::new(scene.width, scene.height)?;
    for pixel in frame.bytes_mut().as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&background);
    }

    for (node_index, node) in scene.nodes.iter().enumerate() {
        let base_path = format!("nodes[{node_index}]");
        let rect_node = node.as_rect().ok_or_else(|| {
            format!(
                "{base_path}.kind: unsupported node kind {:?} for rectangle rasterization",
                node.kind()
            )
        })?;
        let x = animated_origin(rect_node.x, rect_node.keys.get("x"), index)
            .map_err(|err| format!("{base_path}.x: {err}"))?;
        let y = animated_origin(rect_node.y, rect_node.keys.get("y"), index)
            .map_err(|err| format!("{base_path}.y: {err}"))?;
        let width_value = animated_value(rect_node.width, rect_node.keys.get("width"), index)
            .map_err(|err| format!("{base_path}.width: {err}"))?;
        let height_value = animated_value(rect_node.height, rect_node.keys.get("height"), index)
            .map_err(|err| format!("{base_path}.height: {err}"))?;
        let width = snap_rect_extent(width_value, &format!("{base_path}.width"))?;
        let height = snap_rect_extent(height_value, &format!("{base_path}.height"))?;
        let fill =
            color::parse_hex(&rect_node.fill).map_err(|err| format!("{base_path}.fill: {err}"))?;

        let rect = Rect {
            x,
            y,
            width,
            height,
        };
        let spans = rectangle_spans(rect, scene.width, scene.height)?;
        let frame_width = frame.width() as usize;
        let bytes = frame.bytes_mut();
        for span in spans {
            for x in span.x_start..span.x_end {
                let offset = (span.y as usize * frame_width + x as usize) * 4;
                let dst = [
                    bytes[offset],
                    bytes[offset + 1],
                    bytes[offset + 2],
                    bytes[offset + 3],
                ];
                bytes[offset..offset + 4].copy_from_slice(&blend::over(fill, dst));
            }
        }
    }

    Ok(frame)
}
