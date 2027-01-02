use flash_render::geometry::{
    shape_debug_overlay, AffineTransform, DebugPoint, FloatRect, GroupTransformContext, Rect,
};

fn float_rect(x: f64, y: f64, width: f64, height: f64) -> FloatRect {
    FloatRect::new(x, y, width, height).unwrap()
}

fn assert_point(actual: DebugPoint, x: f64, y: f64) {
    assert_eq!(actual, DebugPoint { x, y });
}

#[test]
fn nested_transformed_shape_guides_match_exact_corners_and_integer_bounds() {
    let root = GroupTransformContext::root(80, 80);
    let scale = AffineTransform::scaling(2.0, 2.0).unwrap();
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();
    let outer = root
        .enter_group(5.0, 5.0, 20.0, 20.0, Some(&scale))
        .unwrap();
    let inner = outer
        .enter_group(1.25, 2.5, 8.0, 8.0, Some(&rotate))
        .unwrap();
    let child = float_rect(0.5, 0.25, 2.0, 1.0);

    let overlay = inner.debug_overlay(&child).unwrap();
    assert_point(overlay.outline[0], 8.0, 9.0);
    assert_point(overlay.outline[1], 8.0, 5.0);
    assert_point(overlay.outline[2], 10.0, 5.0);
    assert_point(overlay.outline[3], 10.0, 9.0);
    assert_eq!(
        overlay.bounds,
        Some(Rect {
            x: 8,
            y: 5,
            width: 2,
            height: 4,
        })
    );

    let min_x = overlay
        .outline
        .iter()
        .map(|point| point.x)
        .fold(f64::INFINITY, f64::min);
    let max_x = overlay
        .outline
        .iter()
        .map(|point| point.x)
        .fold(f64::NEG_INFINITY, f64::max);
    let min_y = overlay
        .outline
        .iter()
        .map(|point| point.y)
        .fold(f64::INFINITY, f64::min);
    let max_y = overlay
        .outline
        .iter()
        .map(|point| point.y)
        .fold(f64::NEG_INFINITY, f64::max);
    let bounds = overlay.bounds.unwrap();
    assert_eq!(bounds.x, min_x.floor() as i32);
    assert_eq!(bounds.y, min_y.floor() as i32);
    assert_eq!(bounds.end_x(), max_x.ceil() as i64);
    assert_eq!(bounds.end_y(), max_y.ceil() as i64);
}

#[test]
fn root_clip_bounds_are_reflected_without_changing_exact_guide_coordinates() {
    let root = GroupTransformContext::root(9, 9);
    let scale = AffineTransform::scaling(2.0, 2.0).unwrap();
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();
    let outer = root
        .enter_group(5.0, 5.0, 20.0, 20.0, Some(&scale))
        .unwrap();
    let inner = outer
        .enter_group(1.25, 2.5, 8.0, 8.0, Some(&rotate))
        .unwrap();
    let child = float_rect(0.5, 0.25, 2.0, 1.0);

    let overlay = inner.debug_overlay(&child).unwrap();
    assert_point(overlay.outline[0], 8.0, 9.0);
    assert_point(overlay.outline[2], 10.0, 5.0);
    assert_eq!(
        overlay.bounds,
        Some(Rect {
            x: 8,
            y: 5,
            width: 1,
            height: 4,
        })
    );
}

#[test]
fn json_output_is_stable_compact_and_machine_readable() {
    let shape = float_rect(1.5, -2.25, 2.0, 3.0);
    let translation = AffineTransform::translation(4.5, 5.5).unwrap();
    let overlay = shape_debug_overlay(&shape, &translation).unwrap();

    assert_eq!(
        overlay.to_json(),
        concat!(
            "{\"outline\":[",
            "{\"x\":6,\"y\":3.25},",
            "{\"x\":8,\"y\":3.25},",
            "{\"x\":8,\"y\":6.25},",
            "{\"x\":6,\"y\":6.25}",
            "],\"bounds\":{\"x\":6,\"y\":3,\"width\":2,\"height\":4}}"
        )
    );
}

#[test]
fn empty_and_clipped_out_shapes_keep_degenerate_guides_without_bounds() {
    let translation = AffineTransform::translation(2.0, 3.0).unwrap();
    let empty = float_rect(1.0, 1.0, 0.0, 2.0);
    let overlay = shape_debug_overlay(&empty, &translation).unwrap();
    assert_eq!(overlay.bounds, None);
    assert_point(overlay.outline[0], 3.0, 4.0);
    assert_point(overlay.outline[2], 3.0, 6.0);
    assert!(overlay.to_json().ends_with("\"bounds\":null}"));

    let root = GroupTransformContext::root(4, 4);
    let offscreen = root.enter_group(20.0, 0.0, 4.0, 4.0, None).unwrap();
    let child = float_rect(0.0, 0.0, 2.0, 2.0);
    let overlay = offscreen.debug_overlay(&child).unwrap();
    assert_eq!(overlay.bounds, None);
    assert_point(overlay.outline[0], 20.0, 0.0);
}

#[test]
fn unrepresentable_bounds_and_nonfinite_guides_are_explicit_errors() {
    let shape = float_rect(0.0, 0.0, 3.0, 2.0);
    let too_wide = AffineTransform::scaling(1e12, 1.0).unwrap();
    assert!(shape_debug_overlay(&shape, &too_wide).is_err());

    let overflow = AffineTransform::scaling(f64::MAX, 1.0).unwrap();
    assert!(shape_debug_overlay(&shape, &overflow).is_err());

    let mut invalid = shape;
    invalid.x = f64::NAN;
    assert!(shape_debug_overlay(&invalid, &AffineTransform::IDENTITY).is_err());
}
