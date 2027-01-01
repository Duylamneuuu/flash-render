use flash_render::blend::over;

#[test]
fn transparent_source_leaves_destination_unchanged() {
    let dst = [17, 91, 201, 43];
    assert_eq!(over([250, 100, 50, 0], dst), dst);
}

#[test]
fn opaque_source_replaces_destination_exactly() {
    let src = [250, 100, 50, 255];
    assert_eq!(over(src, [17, 91, 201, 43]), src);
}

#[test]
fn transparent_over_transparent_is_canonical_black() {
    assert_eq!(over([250, 100, 50, 0], [17, 91, 201, 0]), [0, 0, 0, 0]);
}

#[test]
fn half_alpha_matches_reference_values() {
    assert_eq!(
        over([200, 100, 50, 128], [20, 40, 60, 128]),
        [140, 80, 53, 192]
    );
}

#[test]
fn rounds_nearest_integer_at_alpha_boundaries() {
    assert_eq!(
        over([255, 0, 0, 128], [0, 0, 255, 255]),
        [128, 0, 127, 255]
    );
    assert_eq!(
        over([10, 20, 30, 1], [200, 210, 220, 254]),
        [199, 209, 219, 254]
    );
}
