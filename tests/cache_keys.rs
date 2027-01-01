use flash_render::cache::{
    keyframe_value_edit_span, subtract_ranges, CacheKey, FrameRange, NodeDependency,
};

fn range(start: u32, end: u32) -> FrameRange {
    FrameRange::new(start, end).unwrap()
}

fn node(id: &str, fingerprint: u64, start: u32, end: u32) -> NodeDependency {
    NodeDependency::new(id, fingerprint, range(start, end)).unwrap()
}

fn key(nodes: Vec<NodeDependency>) -> CacheKey {
    CacheKey::new("renderer-v1", "scene-v1", 11, 22, nodes, range(0, 30)).unwrap()
}

fn tuple_ranges(ranges: &[FrameRange]) -> Vec<(u32, u32)> {
    ranges.iter().map(|r| (r.start(), r.end())).collect()
}

#[test]
fn frame_ranges_are_half_open_and_intersect() {
    let r = range(10, 20);
    assert!(r.contains(10));
    assert!(r.contains(19));
    assert!(!r.contains(20));
    assert_eq!(r.frame_count(), 10);
    assert_eq!(
        tuple_ranges(&[r.intersection(&range(15, 25)).unwrap()]),
        vec![(15, 20)]
    );
    assert!(r.intersection(&range(20, 30)).is_none());
}

#[test]
fn rejects_empty_frame_ranges_and_duplicate_node_ids() {
    assert!(FrameRange::new(10, 10)
        .expect_err("empty range must fail")
        .contains("end"));
    let err = CacheKey::new(
        "renderer-v1",
        "scene-v1",
        11,
        22,
        vec![node("caption", 1, 10, 20), node("caption", 2, 0, 5)],
        range(0, 30),
    )
    .expect_err("duplicate node IDs must fail");
    assert!(err.contains("duplicate"), "unexpected error: {err}");
}

#[test]
fn changing_visible_node_invalidates_its_span_only() {
    let before = key(vec![
        node("background", 9, 0, 30),
        node("caption", 1, 10, 20),
    ]);
    let after = key(vec![
        node("background", 9, 0, 30),
        node("caption", 2, 10, 20),
    ]);

    assert_eq!(
        tuple_ranges(&before.invalidation_spans(&after)),
        vec![(10, 20)]
    );
    assert_eq!(
        tuple_ranges(&before.reusable_ranges(&after)),
        vec![(0, 10), (20, 30)],
        "unrelated spans must remain reusable"
    );
}

#[test]
fn unchanged_node_keeps_unrelated_span_reusable() {
    let before = key(vec![node("caption", 1, 0, 5)]);
    let after = key(vec![node("caption", 1, 0, 5)]);
    assert!(before.invalidation_spans(&after).is_empty());
    assert_eq!(tuple_ranges(&before.reusable_ranges(&after)), vec![(0, 30)]);
}

#[test]
fn added_and_removed_nodes_invalidate_their_spans() {
    let before = key(vec![node("background", 9, 0, 30), node("old", 1, 2, 8)]);
    let after = key(vec![node("background", 9, 0, 30), node("new", 1, 12, 18)]);
    assert_eq!(
        tuple_ranges(&before.invalidation_spans(&after)),
        vec![(2, 8), (12, 18)]
    );
    assert_eq!(
        tuple_ranges(&before.reusable_ranges(&after)),
        vec![(0, 2), (8, 12), (18, 30)]
    );
}

#[test]
fn moving_a_nodes_time_span_invalidates_old_and_new_spans() {
    let before = key(vec![node("caption", 1, 5, 10)]);
    let after = key(vec![node("caption", 1, 15, 20)]);
    assert_eq!(
        tuple_ranges(&before.invalidation_spans(&after)),
        vec![(5, 10), (15, 20)]
    );
}

#[test]
fn global_identity_changes_invalidate_the_whole_cached_range() {
    let before = key(vec![node("caption", 1, 0, 5)]);
    let mut after_nodes = before.nodes().to_vec();
    after_nodes[0] = node("caption", 1, 0, 5);
    let after =
        CacheKey::new("renderer-v1", "scene-v1", 99, 22, after_nodes, range(0, 30)).unwrap();
    assert_eq!(
        tuple_ranges(&before.invalidation_spans(&after)),
        vec![(0, 30)]
    );
    assert!(before.reusable_ranges(&after).is_empty());
}

#[test]
fn reordered_nodes_are_conservatively_invalidated() {
    let before = key(vec![node("a", 1, 0, 10), node("b", 2, 5, 15)]);
    let after = key(vec![node("b", 2, 5, 15), node("a", 1, 0, 10)]);
    assert_eq!(
        tuple_ranges(&before.invalidation_spans(&after)),
        vec![(0, 30)]
    );
}

#[test]
fn subtract_ranges_handles_touching_and_covering_spans() {
    assert_eq!(
        tuple_ranges(&subtract_ranges(range(0, 10), &[range(0, 5), range(5, 10)])),
        Vec::<(u32, u32)>::new()
    );
    assert_eq!(
        tuple_ranges(&subtract_ranges(range(0, 10), &[range(3, 6)])),
        vec![(0, 3), (6, 10)]
    );
}

#[test]
fn interior_keyframe_edit_dirty_span_covers_exactly_two_neighboring_intervals() {
    let keys = [(0, 10.0), (10, 20.0), (20, 30.0)];
    let dirty = keyframe_value_edit_span(&keys, 10, 30).unwrap();
    assert_eq!((dirty.start(), dirty.end()), (1, 20));
    assert_eq!(
        tuple_ranges(&subtract_ranges(range(0, 30), &[dirty])),
        vec![(0, 1), (20, 30)],
        "unchanged endpoint frames and unrelated frames remain reusable"
    );
}

#[test]
fn boundary_keyframe_edits_include_clamped_timeline_tails() {
    let keys = [(4, 10.0), (10, 20.0), (16, 30.0)];
    let first = keyframe_value_edit_span(&keys, 4, 24).unwrap();
    assert_eq!((first.start(), first.end()), (0, 10));
    let last = keyframe_value_edit_span(&keys, 16, 24).unwrap();
    assert_eq!((last.start(), last.end()), (11, 24));
    let single = keyframe_value_edit_span(&[(7, 1.0)], 7, 24).unwrap();
    assert_eq!((single.start(), single.end()), (0, 24));
}

#[test]
fn adjacent_keyframe_boundary_edit_dirties_only_the_edited_frame() {
    let keys = [(0, 0.0), (1, 1.0), (2, 2.0)];
    let dirty = keyframe_value_edit_span(&keys, 1, 10).unwrap();
    assert_eq!((dirty.start(), dirty.end()), (1, 2));
}

#[test]
fn keyframe_dirty_span_clips_to_node_active_frames() {
    let keys = [(0, 0.0), (10, 1.0), (20, 2.0)];
    let visible = node("caption", 1, 15, 25);
    let dirty = visible.keyframe_value_dirty_span(&keys, 10, 30).unwrap();
    assert_eq!(
        tuple_ranges(dirty.as_slice()),
        vec![(15, 20)],
        "frame 20 keeps the unchanged next key value"
    );
    let inactive = node("caption", 1, 20, 30);
    assert_eq!(
        inactive.keyframe_value_dirty_span(&keys, 10, 30).unwrap(),
        None
    );
}

#[test]
fn keyframe_edit_span_rejects_invalid_tracks_and_unknown_keys() {
    assert!(keyframe_value_edit_span(&[(0, 0.0)], 0, 0)
        .unwrap_err()
        .contains("timeline"));
    assert!(keyframe_value_edit_span(&[], 0, 10)
        .unwrap_err()
        .contains("non-empty"));
    assert!(keyframe_value_edit_span(&[(0, 0.0), (0, 1.0)], 0, 10)
        .unwrap_err()
        .contains("greater"));
    assert!(keyframe_value_edit_span(&[(10, 0.0)], 10, 10)
        .unwrap_err()
        .contains("outside"));
    assert!(keyframe_value_edit_span(&[(0, f64::NAN)], 0, 10)
        .unwrap_err()
        .contains("finite"));
    assert!(keyframe_value_edit_span(&[(0, 0.0), (10, 1.0)], 5, 20)
        .unwrap_err()
        .contains("not present"));
}
