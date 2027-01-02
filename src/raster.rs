//! Clipped shape coverage spans.
//!
//! The raster lane converts shapes into row-major horizontal spans. Every span
//! uses end-exclusive coordinates in the target viewport and rows are emitted
//! in ascending `y` order. Circle coverage is deterministic center sampling: a
//! pixel is covered when its center lies inside the circle.

use crate::blend;
use crate::canvas::{Frame, MAX_AXIS, MAX_PIXELS};
use crate::color;
use crate::geometry::{AffineTransform, FloatRect, Rect};
use crate::image::ImageAssetCache;
use crate::motion::{self, GroupTimeTransform, RepeatRange};
use crate::scene::{fingerprint_scene, GroupBlendMode, LayerFingerprint, Node, Scene, TextAlign};
use crate::text::{
    glyph_bitmap, glyph_metrics, layout_text, TextAlignment, GLYPH_HEIGHT, LINE_ADVANCE,
    MAX_GLYPH_WIDTH,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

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

#[derive(Clone)]
struct GroupClip {
    root_to_local: AffineTransform,
    width: f64,
    height: f64,
}

#[derive(Clone)]
struct RenderContext {
    local_to_root: AffineTransform,
    clips: Vec<GroupClip>,
}

impl RenderContext {
    fn root() -> RenderContext {
        RenderContext {
            local_to_root: AffineTransform::IDENTITY,
            clips: Vec::new(),
        }
    }

    fn enter_group(
        &self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        transform: Option<&AffineTransform>,
    ) -> Result<RenderContext, String> {
        let translation = AffineTransform::translation(x, y)?;
        let local_to_parent = match transform {
            Some(transform) => transform.then(&translation)?,
            None => translation,
        };
        let local_to_root = local_to_parent.then(&self.local_to_root)?;
        let (root_to_local, width, height) = match local_to_root.inverse() {
            Ok(inverse) => (inverse, width, height),
            // Singular transforms collapse child area to a line or point. The
            // pixel-center area sampler treats that as empty rather than
            // failing an otherwise valid scene.
            Err(_) => (AffineTransform::IDENTITY, 0.0, 0.0),
        };
        let mut clips = self.clips.clone();
        clips.push(GroupClip {
            root_to_local,
            width,
            height,
        });
        Ok(RenderContext {
            local_to_root,
            clips,
        })
    }
}

fn clips_contain(clips: &[GroupClip], x: f64, y: f64) -> bool {
    clips.iter().all(|clip| {
        let Ok((local_x, local_y)) = clip.root_to_local.transform_point(x, y) else {
            return false;
        };
        local_x >= 0.0 && local_x < clip.width && local_y >= 0.0 && local_y < clip.height
    })
}

fn target_bounds(frame: &Frame, origin_x: i32, origin_y: i32) -> Rect {
    Rect {
        x: origin_x,
        y: origin_y,
        width: frame.width(),
        height: frame.height(),
    }
}

fn composite_source_pixel(frame: &mut Frame, x: u32, y: u32, src: [u8; 4]) {
    let width = frame.width() as usize;
    let bytes = frame.bytes_mut();
    let offset = (y as usize * width + x as usize) * 4;
    let dst = [
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ];
    bytes[offset..offset + 4].copy_from_slice(&blend::over(src, dst));
}

/// Rasterize one local shape through the current nested transform.
///
/// Coverage is sampled at root pixel centers after inverse transformation.
/// Conservative integer bounds limit the scan, while exact group-local clip
/// tests prevent rotated conservative bounds from leaking paint outside a clip.
fn render_leaf<F>(
    frame: &mut Frame,
    target_origin_x: i32,
    target_origin_y: i32,
    context: &RenderContext,
    shape: FloatRect,
    path: &str,
    mut sample: F,
) -> Result<(), String>
where
    F: FnMut(f64, f64) -> Option<[u8; 4]>,
{
    if shape.is_empty() {
        return Ok(());
    }
    let root_to_local = match context.local_to_root.inverse() {
        Ok(inverse) => inverse,
        // A singular transform collapses the shape to a line or point. Such a
        // shape has no positive-area pixel-center coverage in this lane.
        Err(_) => return Ok(()),
    };
    let bounds = shape
        .transformed_bounds(&context.local_to_root)
        .map_err(|err| format!("{path}: transformed bounds: {err}"))?;
    let target = target_bounds(frame, target_origin_x, target_origin_y);
    let Some(visible) = bounds.intersection(&target) else {
        return Ok(());
    };

    for y in i64::from(visible.y)..visible.end_y() {
        for x in i64::from(visible.x)..visible.end_x() {
            let root_x = x as f64 + 0.5;
            let root_y = y as f64 + 0.5;
            if !clips_contain(&context.clips, root_x, root_y) {
                continue;
            }
            let (local_x, local_y) = root_to_local
                .transform_point(root_x, root_y)
                .map_err(|err| format!("{path}: inverse transform: {err}"))?;
            let Some(src) = sample(local_x, local_y) else {
                continue;
            };
            let target_x = u32::try_from(x - i64::from(target_origin_x))
                .map_err(|_| format!("{path}: target x outside frame"))?;
            let target_y = u32::try_from(y - i64::from(target_origin_y))
                .map_err(|_| format!("{path}: target y outside frame"))?;
            composite_source_pixel(frame, target_x, target_y, src);
        }
    }
    Ok(())
}

fn scaled_frame_pixel(
    source: &Frame,
    x: f64,
    y: f64,
    output_width: u32,
    output_height: u32,
    local_x: f64,
    local_y: f64,
) -> Option<[u8; 4]> {
    if output_width == 0 || output_height == 0 {
        return None;
    }
    let width = f64::from(output_width);
    let height = f64::from(output_height);
    if local_x < x || local_y < y || local_x >= x + width || local_y >= y + height {
        return None;
    }
    let source_x = ((local_x - x) / width * f64::from(source.width()))
        .floor()
        .min(f64::from(source.width() - 1)) as u32;
    let source_y = ((local_y - y) / height * f64::from(source.height()))
        .floor()
        .min(f64::from(source.height() - 1)) as u32;
    source
        .pixel(source_x, source_y)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
}

/// Aspect-fit without imposing frame-allocation axis limits on the scene-space
/// destination box. Rasterization never allocates the box; only its visible
/// intersection with the viewport is scanned.
fn scene_aspect_fit(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
) -> crate::image::Fit {
    let source_width = u128::from(source_width);
    let source_height = u128::from(source_height);
    let target_width = u128::from(target_width);
    let target_height = u128::from(target_height);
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
    crate::image::Fit {
        x: ((target_width - width) / 2) as u32,
        y: ((target_height - height) / 2) as u32,
        width: width as u32,
        height: height as u32,
    }
}

struct AssetResolver<'a> {
    cache: Option<&'a mut ImageAssetCache>,
    generation_cache: Option<&'a mut ImageAssetCache>,
    generation_sources: BTreeSet<String>,
    track_asset_inputs: bool,
    tracked_assets: BTreeMap<String, u64>,
}

impl<'a> AssetResolver<'a> {
    fn without_assets() -> AssetResolver<'a> {
        AssetResolver {
            cache: None,
            generation_cache: None,
            generation_sources: BTreeSet::new(),
            track_asset_inputs: false,
            tracked_assets: BTreeMap::new(),
        }
    }

    fn with_cache(cache: &'a mut ImageAssetCache) -> AssetResolver<'a> {
        AssetResolver {
            cache: Some(cache),
            generation_cache: None,
            generation_sources: BTreeSet::new(),
            track_asset_inputs: false,
            tracked_assets: BTreeMap::new(),
        }
    }

    fn with_cache_tracking_inputs(cache: &'a mut ImageAssetCache) -> AssetResolver<'a> {
        AssetResolver {
            cache: Some(cache),
            generation_cache: None,
            generation_sources: BTreeSet::new(),
            track_asset_inputs: true,
            tracked_assets: BTreeMap::new(),
        }
    }

    fn with_shared_generation_cache<'b>(
        &'b mut self,
        generation_cache: &'b mut ImageAssetCache,
        generation_sources: BTreeSet<String>,
    ) -> AssetResolver<'b> {
        AssetResolver {
            cache: self.cache.as_deref_mut(),
            generation_cache: Some(generation_cache),
            generation_sources,
            track_asset_inputs: false,
            tracked_assets: BTreeMap::new(),
        }
    }

    fn decode(&mut self, source: &str, path: &str) -> Result<std::sync::Arc<Frame>, String> {
        if self.cache.is_none() {
            return Err(format!(
                "{path}: image rendering requires an ImageAssetCache; use render_frame_with_assets"
            ));
        }
        let before = if self.track_asset_inputs && !self.tracked_assets.contains_key(source) {
            Some(self.asset_fingerprint(source)?)
        } else {
            None
        };
        let cache = if self.generation_sources.contains(source) {
            self.generation_cache.as_deref_mut()
        } else {
            self.cache.as_deref_mut()
        };
        let Some(cache) = cache else {
            return Err(format!(
                "{path}: image rendering requires an ImageAssetCache; use render_frame_with_assets"
            ));
        };
        let decoded = cache
            .decode_png_cached(source)
            .map_err(|err| format!("{path}: {err}"))?;
        if let Some(fingerprint) = before {
            self.tracked_assets.insert(source.to_string(), fingerprint);
        }
        Ok(decoded)
    }

    fn tracked_asset_inputs(&mut self) -> Result<Vec<StaticAssetInput>, String> {
        let tracked = self.tracked_assets.clone();
        tracked
            .into_iter()
            .map(|(source, before)| {
                let after = self.asset_fingerprint(&source)?;
                if after != before {
                    return Err(format!(
                        "static background asset bytes changed while snapshotting {source:?}; retry construction"
                    ));
                }
                Ok(StaticAssetInput {
                    source,
                    fingerprint: after,
                })
            })
            .collect()
    }

    fn project_root(&self) -> Option<std::path::PathBuf> {
        self.cache
            .as_deref()
            .map(|cache| cache.root().to_path_buf())
    }

    fn asset_fingerprint(&mut self, source: &str) -> Result<u64, String> {
        let Some(cache) = self.cache.as_deref() else {
            return Err(format!(
                "static background asset {source:?} requires an ImageAssetCache"
            ));
        };
        let path = cache.resolve_asset_path(source)?;
        let mut file = std::fs::File::open(&path)
            .map_err(|err| format!("static background asset {source:?} read failed: {err}"))?;
        let mut fingerprint = 0xcbf2_9ce4_8422_2325u64;
        let mix = |byte: u8, fingerprint: &mut u64| {
            *fingerprint ^= u64::from(byte);
            *fingerprint = fingerprint.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for byte in file
            .metadata()
            .map_err(|err| format!("static background asset {source:?} metadata failed: {err}"))?
            .len()
            .to_le_bytes()
        {
            mix(byte, &mut fingerprint);
        }
        let mut buffer = [0u8; 8192];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|err| format!("static background asset {source:?} read failed: {err}"))?;
            if read == 0 {
                break;
            }
            for byte in &buffer[..read] {
                mix(*byte, &mut fingerprint);
            }
        }
        Ok(fingerprint)
    }
}

fn animated_positive_extent(
    base: f64,
    keys: Option<&crate::scene::Keyframes>,
    frame: u32,
    path: &str,
) -> Result<u32, String> {
    let value = animated_value(base, keys, frame).map_err(|err| format!("{path}: {err}"))?;
    snap_rect_extent(value, path)
}

struct PreparedText {
    layout: crate::text::TextLayout,
    x: f64,
    y: f64,
    size: f64,
    fill: [u8; 4],
}

fn prepare_text(
    node: &crate::scene::TextNode,
    frame_index: u32,
    path: &str,
) -> Result<PreparedText, String> {
    let x = animated_value(node.x, node.keys.get("x"), frame_index)
        .map_err(|err| format!("{path}.x: {err}"))?;
    let y = animated_value(node.y, node.keys.get("y"), frame_index)
        .map_err(|err| format!("{path}.y: {err}"))?;
    let size = animated_value(node.size, node.keys.get("size"), frame_index)
        .map_err(|err| format!("{path}.size: {err}"))?;
    if !size.is_finite() || size <= 0.0 {
        return Err(format!(
            "{path}.size: text size must be finite and positive"
        ));
    }
    let explicit_width = match (node.width, node.keys.get("width")) {
        (Some(width), keys) => Some(
            animated_value(width, keys, frame_index)
                .map_err(|err| format!("{path}.width: {err}"))?,
        ),
        (None, Some(keys)) => Some(
            animated_value(0.0, Some(keys), frame_index)
                .map_err(|err| format!("{path}.width: {err}"))?,
        ),
        (None, None) => None,
    };
    let wrap_width = explicit_width.map(|width| {
        let unscaled = (width / size).floor().max(1.0);
        if unscaled >= f64::from(u32::MAX) {
            u32::MAX
        } else {
            unscaled as u32
        }
    });
    let alignment = match node.align {
        TextAlign::Left => TextAlignment::Left,
        TextAlign::Center => TextAlignment::Center,
        TextAlign::Right => TextAlignment::Right,
    };
    let layout = if explicit_width == Some(0.0) || node.text.is_empty() {
        layout_text("", None, alignment).expect("empty unwrapped text layout cannot fail")
    } else {
        layout_text(&node.text, wrap_width, alignment)
            .map_err(|err| format!("{path}.text: {err}"))?
    };
    let fill = color::parse_hex(&node.fill).map_err(|err| format!("{path}.fill: {err}"))?;
    Ok(PreparedText {
        layout,
        x,
        y,
        size,
        fill,
    })
}

fn sample_prepared_text(text: &PreparedText, local_x: f64, local_y: f64) -> Option<[u8; 4]> {
    let relative_x = local_x - text.x;
    let relative_y = local_y - text.y;
    if relative_x < 0.0 || relative_y < 0.0 {
        return None;
    }
    let line_stride = f64::from(LINE_ADVANCE) * text.size;
    if line_stride <= 0.0 {
        return None;
    }
    let line_index = (relative_y / line_stride).floor();
    if line_index < 0.0 || line_index >= text.layout.lines.len() as f64 {
        return None;
    }
    let line_index = line_index as usize;
    let line = &text.layout.lines[line_index];
    let glyph_y = relative_y / text.size - line_index as f64 * f64::from(LINE_ADVANCE);
    if glyph_y < 0.0 || glyph_y >= f64::from(GLYPH_HEIGHT) {
        return None;
    }
    let row = glyph_y as usize;
    let mut cursor = relative_x / text.size - f64::from(line.x_offset);
    if cursor < 0.0 {
        return None;
    }
    for value in line.text.chars() {
        let metrics = glyph_metrics(value);
        if cursor < f64::from(metrics.advance) {
            if cursor < f64::from(metrics.width) {
                let column = cursor as u32;
                if column < MAX_GLYPH_WIDTH {
                    let mask = 1u8 << (MAX_GLYPH_WIDTH - 1 - column);
                    if glyph_bitmap(value)[row] & mask != 0 {
                        return Some(text.fill);
                    }
                }
            }
            return None;
        }
        cursor -= f64::from(metrics.advance);
    }
    None
}

fn prepared_text_bounds(text: &PreparedText, path: &str) -> Result<FloatRect, String> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    for line in &text.layout.lines {
        if line.text.is_empty() {
            continue;
        }
        let start = f64::from(line.x_offset) * text.size;
        let end = start + f64::from(line.advance_width) * text.size;
        min_x = min_x.min(start);
        max_x = max_x.max(end);
    }
    if !min_x.is_finite() {
        return FloatRect::new(text.x, text.y, 0.0, 0.0).map_err(|err| format!("{path}: {err}"));
    }
    let height = f64::from(text.layout.height) * text.size;
    FloatRect::new(text.x + min_x, text.y, max_x - min_x, height)
        .map_err(|err| format!("{path}: scaled text bounds: {err}"))
}

#[allow(clippy::too_many_arguments)]
fn render_nodes(
    nodes: &[Node],
    frame: &mut Frame,
    target_origin_x: i32,
    target_origin_y: i32,
    context: &RenderContext,
    frame_index: u32,
    path_prefix: &str,
    first_node_index: usize,
    assets: &mut AssetResolver,
) -> Result<(), String> {
    for (node_index, node) in nodes.iter().enumerate() {
        let base_path = format!("{path_prefix}[{}]", first_node_index + node_index);
        match node {
            Node::Rect(rect_node) => {
                let x = animated_origin(rect_node.x, rect_node.keys.get("x"), frame_index)
                    .map_err(|err| format!("{base_path}.x: {err}"))?;
                let y = animated_origin(rect_node.y, rect_node.keys.get("y"), frame_index)
                    .map_err(|err| format!("{base_path}.y: {err}"))?;
                let width = animated_positive_extent(
                    rect_node.width,
                    rect_node.keys.get("width"),
                    frame_index,
                    &format!("{base_path}.width"),
                )?;
                let height = animated_positive_extent(
                    rect_node.height,
                    rect_node.keys.get("height"),
                    frame_index,
                    &format!("{base_path}.height"),
                )?;
                let fill = color::parse_hex(&rect_node.fill)
                    .map_err(|err| format!("{base_path}.fill: {err}"))?;
                let shape = FloatRect::new(
                    f64::from(x),
                    f64::from(y),
                    f64::from(width),
                    f64::from(height),
                )
                .map_err(|err| format!("{base_path}: {err}"))?;
                render_leaf(
                    frame,
                    target_origin_x,
                    target_origin_y,
                    context,
                    shape,
                    &base_path,
                    move |local_x, local_y| {
                        (local_x >= f64::from(x)
                            && local_x < f64::from(x) + f64::from(width)
                            && local_y >= f64::from(y)
                            && local_y < f64::from(y) + f64::from(height))
                        .then_some(fill)
                    },
                )?;
            }
            Node::Circle(circle_node) => {
                let center_x =
                    animated_value(circle_node.x, circle_node.keys.get("x"), frame_index)
                        .map_err(|err| format!("{base_path}.x: {err}"))?;
                let center_y =
                    animated_value(circle_node.y, circle_node.keys.get("y"), frame_index)
                        .map_err(|err| format!("{base_path}.y: {err}"))?;
                let radius = animated_value(
                    circle_node.radius,
                    circle_node.keys.get("radius"),
                    frame_index,
                )
                .map_err(|err| format!("{base_path}.radius: {err}"))?;
                if !center_x.is_finite() || !center_y.is_finite() || !radius.is_finite() {
                    return Err(format!("{base_path}: circle geometry must be finite"));
                }
                if radius < 0.0 {
                    return Err(format!(
                        "{base_path}.radius: circle radius must be non-negative"
                    ));
                }
                let fill = color::parse_hex(&circle_node.fill)
                    .map_err(|err| format!("{base_path}.fill: {err}"))?;
                let shape = FloatRect::new(
                    center_x - radius,
                    center_y - radius,
                    radius * 2.0,
                    radius * 2.0,
                )
                .map_err(|err| format!("{base_path}: {err}"))?;
                let radius_squared = radius * radius;
                if !radius_squared.is_finite() {
                    return Err(format!("{base_path}.radius: circle radius is too large"));
                }
                render_leaf(
                    frame,
                    target_origin_x,
                    target_origin_y,
                    context,
                    shape,
                    &base_path,
                    move |local_x, local_y| {
                        let dx = local_x - center_x;
                        let dy = local_y - center_y;
                        (dx * dx + dy * dy <= radius_squared).then_some(fill)
                    },
                )?;
            }
            Node::Image(image_node) => {
                let x = animated_value(image_node.x, image_node.keys.get("x"), frame_index)
                    .map_err(|err| format!("{base_path}.x: {err}"))?;
                let y = animated_value(image_node.y, image_node.keys.get("y"), frame_index)
                    .map_err(|err| format!("{base_path}.y: {err}"))?;
                let width = animated_positive_extent(
                    image_node.width,
                    image_node.keys.get("width"),
                    frame_index,
                    &format!("{base_path}.width"),
                )?;
                let height = animated_positive_extent(
                    image_node.height,
                    image_node.keys.get("height"),
                    frame_index,
                    &format!("{base_path}.height"),
                )?;
                if width == 0 || height == 0 {
                    continue;
                }
                let source = assets.decode(&image_node.source, &format!("{base_path}.source"))?;
                let fit = scene_aspect_fit(source.width(), source.height(), width, height);
                let fit_x = x + f64::from(fit.x);
                let fit_y = y + f64::from(fit.y);
                let shape =
                    FloatRect::new(fit_x, fit_y, f64::from(fit.width), f64::from(fit.height))
                        .map_err(|err| format!("{base_path}: {err}"))?;
                render_leaf(
                    frame,
                    target_origin_x,
                    target_origin_y,
                    context,
                    shape,
                    &base_path,
                    move |local_x, local_y| {
                        scaled_frame_pixel(
                            &source, fit_x, fit_y, fit.width, fit.height, local_x, local_y,
                        )
                    },
                )?;
            }
            Node::Text(text_node) => {
                let text = prepare_text(text_node, frame_index, &base_path)?;
                let shape = prepared_text_bounds(&text, &base_path)?;
                render_leaf(
                    frame,
                    target_origin_x,
                    target_origin_y,
                    context,
                    shape,
                    &base_path,
                    move |local_x, local_y| sample_prepared_text(&text, local_x, local_y),
                )?;
            }
            Node::Group(group) => {
                let x = animated_value(group.x, group.keys.get("x"), frame_index)
                    .map_err(|err| format!("{base_path}.x: {err}"))?;
                let y = animated_value(group.y, group.keys.get("y"), frame_index)
                    .map_err(|err| format!("{base_path}.y: {err}"))?;
                let width = animated_value(group.width, group.keys.get("width"), frame_index)
                    .map_err(|err| format!("{base_path}.width: {err}"))?;
                let height = animated_value(group.height, group.keys.get("height"), frame_index)
                    .map_err(|err| format!("{base_path}.height: {err}"))?;
                let opacity = animated_value(group.opacity, group.keys.get("opacity"), frame_index)
                    .map_err(|err| format!("{base_path}.opacity: {err}"))?;
                if !(0.0..=1.0).contains(&opacity) {
                    return Err(format!("{base_path}.opacity: opacity must be in 0..=1"));
                }
                let child_context = context
                    .enter_group(x, y, width, height, group.transform.as_ref())
                    .map_err(|err| format!("{base_path}: {err}"))?;
                let time = GroupTimeTransform::new(
                    group.offset,
                    group.repeat.map(|repeat| {
                        RepeatRange::new(repeat.start, repeat.end)
                            .expect("scene validation rejects invalid repeat ranges")
                    }),
                );
                let Some(child_frame) = time
                    .local_frame(frame_index)
                    .map_err(|err| format!("{base_path}.offset: {err}"))?
                else {
                    continue;
                };
                let mode = match group.blend {
                    GroupBlendMode::SourceOver => blend::BlendMode::SourceOver,
                    GroupBlendMode::Multiply => blend::BlendMode::Multiply,
                };
                let opacity_byte = (opacity * 255.0).round() as u8;
                let clip_shape = FloatRect::new(0.0, 0.0, width, height)
                    .map_err(|err| format!("{base_path}: {err}"))?;
                let bounds = clip_shape
                    .transformed_bounds(&child_context.local_to_root)
                    .map_err(|err| format!("{base_path}: transformed group clip: {err}"))?;
                let target = target_bounds(frame, target_origin_x, target_origin_y);
                let Some(visible) = bounds.intersection(&target) else {
                    continue;
                };
                let mut scratch = Frame::new(visible.width, visible.height)?;
                render_nodes(
                    &group.children,
                    &mut scratch,
                    visible.x,
                    visible.y,
                    &child_context,
                    child_frame,
                    &format!("{base_path}.children"),
                    0,
                    assets,
                )?;

                let scratch_row_len = scratch.width() as usize * 4;
                let target_row_len = frame.width() as usize * 4;
                let destination_x = visible.x - target_origin_x;
                for source_y in 0..scratch.height() {
                    let destination_y = visible.y + source_y as i32 - target_origin_y;
                    if destination_y < 0 || destination_y >= frame.height() as i32 {
                        continue;
                    }
                    let source_start = source_y as usize * scratch_row_len;
                    let source_end = source_start + scratch_row_len;
                    let destination_start = destination_y as usize * target_row_len;
                    let destination_end = destination_start + target_row_len;
                    let (source_bytes, destination_bytes) = {
                        let source_bytes = &scratch.bytes()[source_start..source_end];
                        let destination_bytes =
                            &mut frame.bytes_mut()[destination_start..destination_end];
                        (source_bytes, destination_bytes)
                    };
                    blend::composite_row_mode_clipped(
                        destination_bytes,
                        destination_x,
                        source_bytes,
                        opacity_byte,
                        mode,
                    )
                    .map_err(|err| format!("{base_path}: group composition: {err}"))?;
                }
            }
        }
    }
    Ok(())
}

fn node_is_time_independent(node: &Node) -> bool {
    match node {
        Node::Rect(node) => node.keys.is_empty(),
        Node::Circle(node) => node.keys.is_empty(),
        Node::Image(node) => node.keys.is_empty(),
        Node::Text(node) => node.keys.is_empty(),
        Node::Group(node) => {
            node.keys.is_empty()
                && node.offset == 0
                && node.repeat.is_none()
                && node.children.iter().all(node_is_time_independent)
        }
    }
}

fn static_background_prefix_len(nodes: &[Node]) -> usize {
    nodes
        .iter()
        .take_while(|node| node_is_time_independent(node))
        .count()
}

fn validate_frame_index(scene: &Scene, index: u32) -> Result<(), String> {
    let clock = motion::FrameClock::new(scene.fps, scene.frames)
        .map_err(|err| format!("scene timing: {err}"))?;
    clock
        .validate_frame(index)
        .map_err(|err| format!("frame index: {err}"))
}

fn frame_initialized_to_background(scene: &Scene) -> Result<Frame, String> {
    let background =
        color::parse_hex(&scene.background).map_err(|err| format!("background: {err}"))?;
    let mut frame = Frame::new(scene.width, scene.height)?;
    for pixel in frame.bytes_mut().as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&background);
    }
    Ok(frame)
}

fn copy_frame_checked(frame: &Frame) -> Result<Frame, String> {
    let mut copy = Frame::new(frame.width(), frame.height())?;
    copy.bytes_mut().copy_from_slice(frame.bytes());
    Ok(copy)
}

fn render_static_background(
    scene: &Scene,
    static_layers: usize,
    assets: &mut AssetResolver,
) -> Result<Frame, String> {
    validate_frame_index(scene, 0)?;
    let mut frame = frame_initialized_to_background(scene)?;
    render_nodes(
        &scene.nodes[..static_layers],
        &mut frame,
        0,
        0,
        &RenderContext::root(),
        0,
        "nodes",
        0,
        assets,
    )?;
    Ok(frame)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct StaticAssetInput {
    source: String,
    fingerprint: u64,
}

fn collect_image_sources(nodes: &[Node], sources: &mut BTreeSet<String>) {
    for node in nodes {
        match node {
            Node::Image(node) => {
                sources.insert(node.source.clone());
            }
            Node::Group(node) => collect_image_sources(&node.children, sources),
            Node::Rect(_) | Node::Circle(_) | Node::Text(_) => {}
        }
    }
}

fn render_static_background_snapshot(
    scene: &Scene,
    static_layers: usize,
    assets: &mut AssetResolver,
) -> Result<(Frame, Vec<StaticAssetInput>), String> {
    let background = render_static_background(scene, static_layers, assets)?;
    let inputs = assets.tracked_asset_inputs()?;
    Ok((background, inputs))
}

/// Reusable rasterization of the time-independent root-layer prefix.
///
/// The cache is deliberately conservative: only root layers before the first
/// keyframed, delayed, repeated or otherwise time-dependent layer are reused.
/// This keeps reuse correct when moving foreground nodes overlap the static
/// background, because every suffix layer is rasterized again over an exact
/// copy of the cached pixels for each frame. Nested groups are reusable only
/// when their complete subtree is time-independent.
///
/// Scene settings and the fingerprint of the cached prefix are checked before
/// every reused render. Edits to later dynamic layers do not invalidate the
/// cache; edits, removals or insertions affecting the prefix return an error
/// rather than emitting stale pixels. Static image inputs are decoded from the
/// current project bytes with a fresh internal asset cache at construction,
/// then fingerprinted and checked on every reused render; replacement, deletion
/// or use without an asset cache is an explicit error. When a dynamic suffix
/// image shares a static input source, that suffix is decoded through a fresh
/// project cache for the frame so one frame cannot mix old and new generations
/// of the same file. The fingerprint is a cache identity optimization, not a
/// cryptographic integrity proof.
pub struct StaticBackgroundRenderer {
    static_layers: usize,
    settings: u64,
    layer_identity: Vec<LayerFingerprint>,
    asset_inputs: Vec<StaticAssetInput>,
    background: Frame,
}

impl StaticBackgroundRenderer {
    fn build(scene: &Scene, assets: &mut AssetResolver) -> Result<Self, String> {
        let static_layers = static_background_prefix_len(&scene.nodes);
        let (background, asset_inputs) = if let Some(root) = assets.project_root() {
            // Decode static image inputs through a fresh cache so entries already
            // retained by the caller's cache cannot make the snapshot belong to
            // an older asset generation.
            let mut fresh_cache = ImageAssetCache::new(root)
                .map_err(|err| format!("static background asset cache: {err}"))?;
            let mut fresh_assets = AssetResolver::with_cache_tracking_inputs(&mut fresh_cache);
            render_static_background_snapshot(scene, static_layers, &mut fresh_assets)?
        } else {
            render_static_background_snapshot(scene, static_layers, assets)?
        };
        let fingerprint = fingerprint_scene(scene);
        Ok(StaticBackgroundRenderer {
            static_layers,
            settings: fingerprint.settings(),
            layer_identity: fingerprint.layers()[..static_layers].to_vec(),
            asset_inputs,
            background,
        })
    }

    /// Build a reuse cache for a scene whose static prefix has no image nodes.
    ///
    /// If the reusable prefix contains an image this constructor returns an
    /// explicit asset-cache error; use [`Self::with_assets`] for image scenes.
    pub fn new(scene: &Scene) -> Result<Self, String> {
        Self::build(scene, &mut AssetResolver::without_assets())
    }

    /// Build a reuse cache with a project image asset cache.
    pub fn with_assets(scene: &Scene, assets: &mut ImageAssetCache) -> Result<Self, String> {
        Self::build(scene, &mut AssetResolver::with_cache(assets))
    }

    /// Number of bottom root layers whose rasterized pixels are reused.
    pub fn reused_layer_count(&self) -> usize {
        self.static_layers
    }

    fn validate_scene_identity(&self, scene: &Scene) -> Result<(), String> {
        let fingerprint = fingerprint_scene(scene);
        if fingerprint.settings() != self.settings {
            return Err("static background reuse: scene settings changed".to_string());
        }
        if fingerprint.layers().len() < self.static_layers
            || fingerprint.layers()[..self.static_layers] != self.layer_identity
        {
            return Err("static background reuse: cached layer prefix changed".to_string());
        }
        Ok(())
    }

    fn validate_asset_inputs(&self, assets: &mut AssetResolver) -> Result<(), String> {
        for input in &self.asset_inputs {
            let current = assets.asset_fingerprint(&input.source)?;
            if current != input.fingerprint {
                return Err(format!(
                    "static background reuse: asset bytes changed for {:?}",
                    input.source
                ));
            }
        }
        Ok(())
    }

    fn shared_static_asset_sources(&self, nodes: &[Node]) -> BTreeSet<String> {
        let mut sources = BTreeSet::new();
        collect_image_sources(nodes, &mut sources);
        sources
            .into_iter()
            .filter(|source| {
                self.asset_inputs
                    .iter()
                    .any(|input| input.source == *source)
            })
            .collect()
    }

    fn render_inner(
        &self,
        scene: &Scene,
        index: u32,
        assets: &mut AssetResolver,
    ) -> Result<Frame, String> {
        validate_frame_index(scene, index)?;
        self.validate_scene_identity(scene)?;
        self.validate_asset_inputs(assets)?;
        let mut frame = copy_frame_checked(&self.background)
            .map_err(|err| format!("static background reuse copy: {err}"))?;
        let suffix = &scene.nodes[self.static_layers..];
        let shared_sources = self.shared_static_asset_sources(suffix);
        if !shared_sources.is_empty() {
            let Some(root) = assets.project_root() else {
                return Err(
                    "static background reuse: shared image generation requires an ImageAssetCache"
                        .to_string(),
                );
            };
            let mut generation_cache = ImageAssetCache::new(root)
                .map_err(|err| format!("static background shared asset cache: {err}"))?;
            let mut generation_assets =
                assets.with_shared_generation_cache(&mut generation_cache, shared_sources);
            render_nodes(
                suffix,
                &mut frame,
                0,
                0,
                &RenderContext::root(),
                index,
                "nodes",
                self.static_layers,
                &mut generation_assets,
            )?;
        } else {
            render_nodes(
                suffix,
                &mut frame,
                0,
                0,
                &RenderContext::root(),
                index,
                "nodes",
                self.static_layers,
                assets,
            )?;
        }
        self.validate_asset_inputs(assets)?;
        Ok(frame)
    }

    /// Render one frame using cached static background pixels.
    ///
    /// Dynamic suffix image nodes require [`Self::render_frame_with_assets`].
    /// Frame indexes and scene identity are validated exactly before reuse.
    pub fn render_frame(&self, scene: &Scene, index: u32) -> Result<Frame, String> {
        self.render_inner(scene, index, &mut AssetResolver::without_assets())
    }

    /// Render one frame using cached static background pixels and asset input
    /// for dynamic suffix image nodes.
    pub fn render_frame_with_assets(
        &self,
        scene: &Scene,
        index: u32,
        assets: &mut ImageAssetCache,
    ) -> Result<Frame, String> {
        self.render_inner(scene, index, &mut AssetResolver::with_cache(assets))
    }
}

fn render_frame_inner(
    scene: &Scene,
    index: u32,
    assets: &mut AssetResolver,
) -> Result<Frame, String> {
    validate_frame_index(scene, index)?;
    let mut frame = frame_initialized_to_background(scene)?;
    render_nodes(
        &scene.nodes,
        &mut frame,
        0,
        0,
        &RenderContext::root(),
        index,
        "nodes",
        0,
        assets,
    )?;
    Ok(frame)
}

/// Render one validated v1 scene frame as straight RGBA8.
///
/// The frame is initialized to the scene background, then nodes are painted in
/// scene painter order with source-over composition. Groups compose their
/// children recursively through affine transforms and exact nested clips;
/// positive time offsets keep a branch inactive until its group-local clock
/// starts. Rectangle geometry keeps the contract's floor-to-grid snapping.
/// Pixel centers are inverse-transformed for circles, images and text so
/// nested affine transforms affect every node kind consistently.
///
/// Image nodes require an explicit project asset cache; use
/// [`render_frame_with_assets`] for scenes containing them. Out-of-range frame
/// indexes, malformed colors, non-finite geometry and values outside the
/// integer rectangle representation are explicit errors naming their field path.
pub fn render_frame(scene: &Scene, index: u32) -> Result<Frame, String> {
    render_frame_inner(scene, index, &mut AssetResolver::without_assets())
}

/// Render one frame with a project image asset cache for sprite nodes.
///
/// The cache owns path validation, canonicalization, PNG decoding and reuse.
/// This entry point otherwise follows exactly the same painter-order,
/// clipping and group-time semantics as [`render_frame`].
pub fn render_frame_with_assets(
    scene: &Scene,
    index: u32,
    assets: &mut ImageAssetCache,
) -> Result<Frame, String> {
    render_frame_inner(scene, index, &mut AssetResolver::with_cache(assets))
}
