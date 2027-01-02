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
use crate::scene::{Node, Scene};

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
        Some(track) => motion::snap_rect_origin_track(track, frame),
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
        let Node::Rect(rect_node) = node;
        let base_path = format!("nodes[{node_index}]");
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
