use flash_render::geometry::Rect;

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn negative_origin_clips_to_viewport_with_exclusive_end() {
    let clipped = rect(-5, -3, 10, 8).intersect_viewport(8, 8).unwrap();
    assert_eq!(clipped, rect(0, 0, 5, 5));

    let exact_edge = rect(0, 0, 3, 3).intersect_viewport(3, 3).unwrap();
    assert_eq!(exact_edge, rect(0, 0, 3, 3));
}

#[test]
fn intersects_two_negative_origin_rectangles() {
    let a = rect(-10, -10, 7, 7);
    let b = rect(-6, -8, 10, 10);
    assert_eq!(a.intersection(&b), Some(rect(-6, -8, 3, 5)));
    assert_eq!(b.intersection(&a), Some(rect(-6, -8, 3, 5)));
}

#[test]
fn touching_edges_and_corners_are_empty_output() {
    let a = rect(0, 0, 2, 2);
    assert_eq!(a.intersection(&rect(2, 0, 2, 2)), None);
    assert_eq!(a.intersection(&rect(0, 2, 2, 2)), None);
    assert_eq!(a.intersection(&rect(2, 2, 2, 2)), None);
    assert_eq!(rect(-2, 0, 2, 1).intersect_viewport(4, 4), None);
    assert_eq!(rect(0, -2, 1, 2).intersect_viewport(4, 4), None);
}

#[test]
fn zero_sized_rectangles_and_viewports_are_empty_output() {
    assert!(rect(0, 0, 0, 4).is_empty());
    assert!(rect(0, 0, 4, 0).is_empty());
    assert_eq!(rect(0, 0, 0, 4).intersection(&rect(0, 0, 4, 4)), None);
    assert_eq!(rect(0, 0, 4, 4).intersection(&rect(0, 0, 4, 0)), None);
    assert_eq!(rect(0, 0, 4, 4).intersect_viewport(0, 4), None);
    assert_eq!(rect(0, 0, 4, 4).intersect_viewport(4, 0), None);
}

#[test]
fn extreme_negative_origin_widens_before_addition() {
    let huge = rect(i32::MIN, i32::MIN, u32::MAX, u32::MAX);
    assert_eq!(huge.end_x(), 2_147_483_647);
    assert_eq!(huge.end_y(), 2_147_483_647);
    assert_eq!(huge.intersect_viewport(10, 10), Some(rect(0, 0, 10, 10)));
}

#[test]
fn extreme_positive_coordinates_do_not_overflow() {
    let wide = rect(i32::MAX - 10, 0, u32::MAX, 1);
    assert_eq!(wide.end_x(), 6_442_450_932);
    let near_end = rect(i32::MAX - 5, 0, 20, 1);
    assert_eq!(
        wide.intersection(&near_end),
        Some(rect(i32::MAX - 5, 0, 20, 1))
    );
}

#[test]
fn disjoint_rectangles_are_empty_output() {
    assert_eq!(rect(0, 0, 2, 2).intersection(&rect(10, 0, 2, 2)), None);
    assert_eq!(rect(0, 0, 2, 2).intersection(&rect(0, 10, 2, 2)), None);
    assert_eq!(rect(20, 20, 2, 2).intersect_viewport(4, 4), None);
}
