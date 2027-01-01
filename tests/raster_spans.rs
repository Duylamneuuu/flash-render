use flash_render::geometry::Rect;
use flash_render::raster::{circle_spans, rectangle_spans, Span};

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn span(y: u32, x_start: u32, x_end: u32) -> Span {
    Span { y, x_start, x_end }
}

#[test]
fn partially_visible_rectangle_clips_to_exclusive_viewport() {
    let spans = rectangle_spans(rect(-2, -1, 5, 4), 4, 3).unwrap();
    assert_eq!(spans, vec![span(0, 0, 3), span(1, 0, 3), span(2, 0, 3),]);
    assert!(spans.iter().all(|s| s.x_end <= 4 && s.y < 3));
}

#[test]
fn zero_size_rectangle_and_empty_viewport_emit_no_spans() {
    assert_eq!(rectangle_spans(rect(1, 1, 0, 3), 4, 4).unwrap(), vec![]);
    assert_eq!(rectangle_spans(rect(1, 1, 3, 0), 4, 4).unwrap(), vec![]);
    assert_eq!(rectangle_spans(rect(1, 1, 3, 3), 0, 4).unwrap(), vec![]);
    assert_eq!(rectangle_spans(rect(1, 1, 3, 3), 4, 0).unwrap(), vec![]);
}

#[test]
fn circle_matches_small_reference_grid() {
    // Center (2.5, 2.5), radius 2 over a 5x5 viewport. Pixel centers are
    // integer offsets in this fixture, yielding this reference coverage:
    // ..X..
    // .XXX.
    // XXXXX
    // .XXX.
    // ..X..
    let spans = circle_spans(2.5, 2.5, 2.0, 5, 5).unwrap();
    assert_eq!(
        spans,
        vec![
            span(0, 2, 3),
            span(1, 1, 4),
            span(2, 0, 5),
            span(3, 1, 4),
            span(4, 2, 3),
        ]
    );
    assert_eq!(spans.iter().map(Span::len).sum::<u32>(), 13);
}

#[test]
fn partially_visible_circle_clips_at_viewport_edge() {
    let spans = circle_spans(0.5, 0.5, 1.5, 4, 4).unwrap();
    assert_eq!(spans, vec![span(0, 0, 2), span(1, 0, 2)]);
}

#[test]
fn fractional_circle_boundary_uses_distance_predicate() {
    // The only pixel center is at squared distance 0.25000000000000006,
    // just outside radius squared 0.25. Endpoint rounding must not widen
    // the circle enough to include it.
    assert_eq!(circle_spans(0.1, 0.8, 0.5, 1, 1).unwrap(), vec![]);
}

#[test]
fn exact_tangency_remains_covered() {
    assert_eq!(
        circle_spans(1.5, 0.5, 1.0, 3, 1).unwrap(),
        vec![span(0, 0, 3)]
    );
}

#[test]
fn offscreen_and_zero_radius_circles_emit_no_spans() {
    assert_eq!(circle_spans(-10.0, -10.0, 2.0, 5, 5).unwrap(), vec![]);
    assert_eq!(circle_spans(10.0, 2.0, 2.0, 5, 5).unwrap(), vec![]);
    assert_eq!(circle_spans(2.5, 2.5, 0.0, 5, 5).unwrap(), vec![]);
    assert_eq!(circle_spans(2.5, 2.5, 2.0, 0, 5).unwrap(), vec![]);
}

#[test]
fn invalid_circle_inputs_error_instead_of_panicking() {
    for (center_x, center_y, radius) in [
        (f64::NAN, 0.0, 1.0),
        (0.0, f64::INFINITY, 1.0),
        (0.0, 0.0, -1.0),
        (0.0, 0.0, f64::NAN),
        (0.0, 0.0, f64::INFINITY),
    ] {
        assert!(circle_spans(center_x, center_y, radius, 4, 4).is_err());
    }
}

#[test]
fn oversized_viewports_error_before_emitting_spans() {
    assert!(rectangle_spans(rect(0, 0, 1, 1), 8193, 1).is_err());
    assert!(circle_spans(0.0, 0.0, 1.0, 1, 8193).is_err());
    assert!(rectangle_spans(rect(0, 0, 1, 1), 4096, 4097).is_err());
}
