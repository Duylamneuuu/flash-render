//! Clipped shape coverage spans.
//!
//! The raster lane converts shapes into row-major horizontal spans. Every span
//! uses end-exclusive coordinates in the target viewport and rows are emitted
//! in ascending `y` order. Circle coverage is deterministic center sampling: a
//! pixel is covered when its center lies inside the circle.

use crate::canvas::{MAX_AXIS, MAX_PIXELS};
use crate::geometry::Rect;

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
