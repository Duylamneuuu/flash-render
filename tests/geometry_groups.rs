use flash_render::geometry::{AffineTransform, FloatRect, GroupTransformContext, Rect};

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn float_rect(x: f64, y: f64, width: f64, height: f64) -> FloatRect {
    FloatRect::new(x, y, width, height).unwrap()
}

#[test]
fn translated_group_clips_child_bounds_and_touching_edges_are_empty() {
    let root = GroupTransformContext::root(20, 20);
    let group = root.enter_group(5.0, 5.0, 8.0, 8.0, None).unwrap();
    assert_eq!(group.clip(), Some(rect(5, 5, 8, 8)));

    let overlapping = float_rect(6.0, 6.0, 5.0, 5.0);
    assert_eq!(
        group.child_bounds(&overlapping).unwrap(),
        Some(rect(11, 11, 2, 2))
    );

    let touching = float_rect(8.0, 0.0, 1.0, 1.0);
    assert_eq!(group.child_bounds(&touching).unwrap(), None);
}

#[test]
fn rotated_group_transforms_child_and_clip_to_conservative_bounds() {
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();
    let root = GroupTransformContext::root(30, 30);
    let group = root
        .enter_group(10.0, 10.0, 4.0, 2.0, Some(&rotate))
        .unwrap();

    assert_eq!(group.clip(), Some(rect(10, 6, 2, 4)));
    assert_eq!(
        group.child_bounds(&float_rect(0.0, 0.0, 4.0, 2.0)).unwrap(),
        Some(rect(10, 6, 2, 4))
    );
    assert_eq!(
        group.child_bounds(&float_rect(1.0, 0.0, 2.0, 2.0)).unwrap(),
        Some(rect(10, 7, 2, 2))
    );
}

#[test]
fn nested_groups_compose_optional_transform_before_translation_in_order() {
    let scale = AffineTransform::scaling(2.0, 2.0).unwrap();
    let root = GroupTransformContext::root(40, 40);
    let outer = root
        .enter_group(5.0, 5.0, 20.0, 20.0, Some(&scale))
        .unwrap();
    let inner = outer.enter_group(1.0, 2.0, 10.0, 10.0, None).unwrap();

    assert_eq!(
        inner.local_to_root().transform_point(3.0, 4.0).unwrap(),
        (13.0, 17.0)
    );
    assert_eq!(
        inner.child_bounds(&float_rect(3.0, 4.0, 2.0, 2.0)).unwrap(),
        Some(rect(13, 17, 4, 4))
    );
}

#[test]
fn non_quarter_rotation_keeps_every_transformed_corner_inside_integer_bounds() {
    let angle = std::f64::consts::FRAC_PI_6;
    let rotate = AffineTransform::rotation(angle).unwrap();
    let root = GroupTransformContext::root(80, 80);
    let group = root
        .enter_group(20.0, 20.0, 8.0, 8.0, Some(&rotate))
        .unwrap();
    let child = float_rect(0.25, 0.5, 2.0, 1.5);
    let bounds = group.child_bounds(&child).unwrap().unwrap();

    let sin = angle.sin();
    let cos = angle.cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (x, y) in [
        (child.x, child.y),
        (child.end_x(), child.y),
        (child.x, child.end_y()),
        (child.end_x(), child.end_y()),
    ] {
        let tx = cos * x + sin * y + 20.0;
        let ty = -sin * x + cos * y + 20.0;
        min_x = min_x.min(tx);
        min_y = min_y.min(ty);
        max_x = max_x.max(tx);
        max_y = max_y.max(ty);
    }

    assert_eq!(bounds.x, min_x.floor() as i32);
    assert_eq!(bounds.y, min_y.floor() as i32);
    assert_eq!(bounds.end_x(), max_x.ceil() as i64);
    assert_eq!(bounds.end_y(), max_y.ceil() as i64);
}

#[test]
fn fractional_clip_bounds_expand_outward_instead_of_rounding_inward() {
    let root = GroupTransformContext::root(30, 30);
    let group = root.enter_group(5.0, 5.0, 2.5, 2.5, None).unwrap();
    assert_eq!(group.clip(), Some(rect(5, 5, 3, 3)));

    let child = float_rect(0.0, 0.0, 2.5, 2.5);
    assert_eq!(group.child_bounds(&child).unwrap(), Some(rect(5, 5, 3, 3)));
}

#[test]
fn empty_or_clipped_out_groups_have_no_child_bounds() {
    let root = GroupTransformContext::root(10, 10);
    let empty = root.enter_group(0.0, 0.0, 0.0, 4.0, None).unwrap();
    assert_eq!(empty.clip(), None);
    assert_eq!(
        empty.child_bounds(&float_rect(0.0, 0.0, 1.0, 1.0)).unwrap(),
        None
    );

    let offscreen = root.enter_group(20.0, 0.0, 4.0, 4.0, None).unwrap();
    assert_eq!(offscreen.clip(), None);

    assert_eq!(
        root.child_bounds(&float_rect(0.0, 0.0, 0.0, 1.0)).unwrap(),
        None
    );
}

#[test]
fn invalid_group_dimensions_and_nonfinite_values_are_explicit_errors() {
    let root = GroupTransformContext::root(10, 10);
    for (x, y, width, height) in [
        (f64::NAN, 0.0, 1.0, 1.0),
        (0.0, f64::INFINITY, 1.0, 1.0),
        (0.0, 0.0, -1.0, 1.0),
        (0.0, 0.0, 1.0, -0.5),
        (0.0, 0.0, f64::NAN, 1.0),
    ] {
        assert!(
            root.enter_group(x, y, width, height, None).is_err(),
            "invalid input must fail: {x}, {y}, {width}, {height}"
        );
    }

    assert!(FloatRect::new(0.0, 0.0, -1.0, 1.0).is_err());
    assert!(FloatRect::new(f64::NAN, 0.0, 1.0, 1.0).is_err());
}
