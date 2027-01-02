use flash_render::geometry::{
    transformed_dirty_region, AffineTransform, DirtyRegion, FloatRect, Rect,
};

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

fn assert_region_covers_rect(region: &DirtyRegion, bounds: Rect) {
    for y in bounds.y..bounds.end_y() as i32 {
        for x in bounds.x..bounds.end_x() as i32 {
            assert!(
                region.contains_point(x, y),
                "dirty region misses pixel ({x}, {y}) from {bounds:?}: {region:?}"
            );
        }
    }
}

#[test]
fn moving_node_under_rotation_covers_previous_and_current_bounds() {
    let angle = std::f64::consts::FRAC_PI_4;
    let rotate = AffineTransform::rotation(angle).unwrap();
    let previous = float_rect(0.25, 0.5, 3.0, 2.0);
    let current = float_rect(5.75, 1.5, 3.0, 2.0);

    let region = transformed_dirty_region(&previous, &current, &rotate, &rotate).unwrap();
    let previous_bounds = previous.transformed_bounds(&rotate).unwrap();
    let current_bounds = current.transformed_bounds(&rotate).unwrap();

    assert_eq!(region.len(), 2);
    assert_region_covers_rect(&region, previous_bounds);
    assert_region_covers_rect(&region, current_bounds);
}

#[test]
fn changing_rotation_between_frames_still_covers_both_endpoint_footprints() {
    let local = float_rect(10.0, 10.0, 4.0, 2.0);
    let before = AffineTransform::rotation(0.0).unwrap();
    let after = AffineTransform::rotation(std::f64::consts::FRAC_PI_2).unwrap();

    let region = transformed_dirty_region(&local, &local, &before, &after).unwrap();
    assert_region_covers_rect(&region, local.transformed_bounds(&before).unwrap());
    assert_region_covers_rect(&region, local.transformed_bounds(&after).unwrap());
}

#[test]
fn viewport_clipping_keeps_every_visible_endpoint_pixel() {
    let rotate = AffineTransform::rotation(std::f64::consts::FRAC_PI_6).unwrap();
    let previous = float_rect(-1.0, -1.0, 4.0, 3.0);
    let current = float_rect(7.0, 4.0, 4.0, 3.0);
    let unclipped = transformed_dirty_region(&previous, &current, &rotate, &rotate).unwrap();
    let clipped = unclipped.intersect_viewport(8, 8);

    for endpoint in [previous, current] {
        let bounds = endpoint.transformed_bounds(&rotate).unwrap();
        for y in bounds.y..bounds.end_y() as i32 {
            for x in bounds.x..bounds.end_x() as i32 {
                if (0..8).contains(&x) && (0..8).contains(&y) {
                    assert!(
                        clipped.contains_point(x, y),
                        "clipped region misses visible pixel ({x}, {y})"
                    );
                } else {
                    assert!(
                        !clipped.contains_point(x, y),
                        "clipped region retains offscreen pixel ({x}, {y})"
                    );
                }
            }
        }
    }
}

#[test]
fn nested_duplicate_and_partial_overlap_rectangles_are_deterministic() {
    let mut region = DirtyRegion::empty();
    region.add_rect(rect(2, 2, 2, 2));
    region.add_rect(rect(2, 2, 2, 2));
    assert_eq!(region.rects(), &[rect(2, 2, 2, 2)]);

    region.add_rect(rect(0, 0, 8, 8));
    assert_eq!(region.rects(), &[rect(0, 0, 8, 8)]);

    region.add_rect(rect(7, 7, 3, 3));
    region.add_rect(rect(-2, -2, 2, 2));
    assert_eq!(
        region.rects(),
        &[rect(-2, -2, 2, 2), rect(0, 0, 8, 8), rect(7, 7, 3, 3)],
        "partial overlaps remain separate instead of becoming one large bbox"
    );
}

#[test]
fn empty_endpoints_are_ignored_and_unrepresentable_transforms_error() {
    let empty = float_rect(0.0, 0.0, 0.0, 2.0);
    let current = float_rect(1.0, 1.0, 2.0, 2.0);
    let identity = AffineTransform::IDENTITY;
    let region = transformed_dirty_region(&empty, &current, &identity, &identity).unwrap();
    assert_eq!(region.rects(), &[rect(1, 1, 2, 2)]);

    let both_empty = transformed_dirty_region(&empty, &empty, &identity, &identity).unwrap();
    assert!(both_empty.is_empty());

    let huge = AffineTransform::scaling(1e12, 1.0).unwrap();
    assert!(transformed_dirty_region(&current, &current, &identity, &huge).is_err());
}
