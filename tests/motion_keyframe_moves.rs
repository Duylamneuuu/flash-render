use flash_render::cache::FrameRange;
use flash_render::motion::{
    local_spans_to_parent, move_keyframe, moved_keyframe_parent_spans, moved_keyframe_spans,
    sample, GroupTimeTransform, RepeatRange, MAX_REPEAT_PARENT_SPANS,
};

fn range(start: u32, end: u32) -> FrameRange {
    FrameRange::new(start, end).unwrap()
}

fn tuple_ranges(ranges: &[FrameRange]) -> Vec<(u32, u32)> {
    ranges.iter().map(|r| (r.start(), r.end())).collect()
}

fn inside_any(spans: &[FrameRange], frame: u32) -> bool {
    spans.iter().any(|span| span.contains(frame))
}

fn assert_changed_local_samples_inside(
    before: &[(u32, f64)],
    after: &[(u32, f64)],
    spans: &[FrameRange],
    frames: u32,
) {
    for frame in 0..frames {
        let old = sample(before, frame).unwrap();
        let new = sample(after, frame).unwrap();
        if old != new {
            assert!(
                inside_any(spans, frame),
                "changed sample at frame {frame} outside spans {spans:?}: {old} -> {new}"
            );
        }
    }
}

#[test]
fn move_keyframe_preserves_value_and_reorders_crossed_keys() {
    let keys = [(2, 10.0), (8, 20.0), (14, 30.0), (20, 40.0)];
    assert_eq!(
        move_keyframe(&keys, 1, 17, 24).unwrap(),
        vec![(2, 10.0), (14, 30.0), (17, 20.0), (20, 40.0)]
    );
    assert_eq!(
        move_keyframe(&keys, 1, 8, 24).unwrap(),
        keys,
        "moving to the existing frame is a no-op"
    );
}

#[test]
fn interior_move_span_contains_every_changed_sample() {
    let before = [(2, 0.0), (8, 10.0), (14, 20.0)];
    let after = move_keyframe(&before, 1, 11, 18).unwrap();
    let spans = moved_keyframe_spans(&before, 1, 11, 18).unwrap();

    assert_eq!(tuple_ranges(&spans), vec![(3, 14)]);
    assert_changed_local_samples_inside(&before, &after, &spans, 18);
    assert_eq!(sample(&before, 2).unwrap(), sample(&after, 2).unwrap());
    assert_eq!(sample(&before, 14).unwrap(), sample(&after, 14).unwrap());
}

#[test]
fn crossing_move_widens_to_surrounding_unchanged_keys() {
    let before = [(2, 0.0), (8, 10.0), (14, 20.0), (20, 30.0)];
    let after = move_keyframe(&before, 1, 17, 24).unwrap();
    let spans = moved_keyframe_spans(&before, 1, 17, 24).unwrap();

    assert_eq!(tuple_ranges(&spans), vec![(3, 20)]);
    assert_changed_local_samples_inside(&before, &after, &spans, 24);
}

#[test]
fn first_and_last_key_boundary_moves_keep_equal_clamped_endpoints() {
    let first_before = [(4, 10.0), (10, 20.0), (16, 30.0)];
    let first_after = move_keyframe(&first_before, 0, 2, 24).unwrap();
    let first_spans = moved_keyframe_spans(&first_before, 0, 2, 24).unwrap();
    assert_eq!(tuple_ranges(&first_spans), vec![(3, 10)]);
    assert_changed_local_samples_inside(&first_before, &first_after, &first_spans, 24);
    for frame in 0..=2 {
        assert_eq!(
            sample(&first_before, frame).unwrap(),
            sample(&first_after, frame).unwrap(),
            "frame {frame} is clamped to the unchanged first-key value"
        );
    }

    let last_before = [(0, 0.0), (6, 10.0), (12, 20.0)];
    let last_after = move_keyframe(&last_before, 2, 15, 20).unwrap();
    let last_spans = moved_keyframe_spans(&last_before, 2, 15, 20).unwrap();
    assert_eq!(tuple_ranges(&last_spans), vec![(7, 15)]);
    assert_changed_local_samples_inside(&last_before, &last_after, &last_spans, 20);
    for frame in 15..20 {
        assert_eq!(
            sample(&last_before, frame).unwrap(),
            sample(&last_after, frame).unwrap(),
            "frame {frame} is clamped to the unchanged last-key value"
        );
    }
}

#[test]
fn no_move_and_single_key_move_have_no_dirty_frames() {
    let keys = [(2, 0.0), (8, 10.0)];
    assert!(moved_keyframe_spans(&keys, 1, 8, 12).unwrap().is_empty());
    assert!(moved_keyframe_spans(&[(4, 3.0)], 0, 9, 12)
        .unwrap()
        .is_empty());
}

#[test]
fn repeated_parent_spans_cover_every_changed_repeat_sample() {
    let before = [(2, 0.0), (8, 10.0), (14, 20.0)];
    let after = move_keyframe(&before, 1, 11, 18).unwrap();
    let transform = GroupTimeTransform::new(4, Some(RepeatRange::new(0, 6).unwrap()));
    let spans = moved_keyframe_parent_spans(&before, 1, 11, 18, transform, 20).unwrap();

    assert_eq!(tuple_ranges(&spans), vec![(7, 10), (13, 16), (19, 20)]);
    for parent in 0..20 {
        let Some(local) = transform.local_frame(parent).unwrap() else {
            continue;
        };
        if local >= 18 {
            continue;
        }
        let old = sample(&before, local).unwrap();
        let new = sample(&after, local).unwrap();
        if old != new {
            assert!(
                inside_any(&spans, parent),
                "changed repeat sample at parent {parent} local {local} outside spans {spans:?}"
            );
        }
    }
}

#[test]
fn repeat_mapping_includes_pre_repeat_once_and_final_partial_cycle() {
    let transform = GroupTimeTransform::new(0, Some(RepeatRange::new(4, 10).unwrap()));
    let spans = local_spans_to_parent(&[range(2, 6)], transform, 16).unwrap();
    assert_eq!(tuple_ranges(&spans), vec![(2, 6), (10, 12)]);

    let partial = GroupTimeTransform::new(0, Some(RepeatRange::new(4, 10).unwrap()));
    let spans = local_spans_to_parent(&[range(2, 6)], partial, 11).unwrap();
    assert_eq!(tuple_ranges(&spans), vec![(2, 6), (10, 11)]);
}

#[test]
fn repeat_mapping_drops_unreachable_post_repeat_time_and_applies_offsets() {
    let repeat = GroupTimeTransform::new(0, Some(RepeatRange::new(0, 6).unwrap()));
    assert!(local_spans_to_parent(&[range(6, 15)], repeat, 30)
        .unwrap()
        .is_empty());

    let no_repeat = GroupTimeTransform::new(-3, None);
    let spans = local_spans_to_parent(&[range(4, 8)], no_repeat, 20).unwrap();
    assert_eq!(tuple_ranges(&spans), vec![(1, 5)]);

    let delayed = GroupTimeTransform::new(5, None);
    assert!(local_spans_to_parent(&[range(0, 3)], delayed, 5)
        .unwrap()
        .is_empty());
}

#[test]
fn repeat_mapping_interleaves_multiple_residue_spans_in_parent_order() {
    let transform = GroupTimeTransform::new(0, Some(RepeatRange::new(0, 10).unwrap()));
    let spans = local_spans_to_parent(&[range(1, 2), range(8, 9)], transform, 30).unwrap();
    assert_eq!(
        tuple_ranges(&spans),
        vec![(1, 2), (8, 9), (11, 12), (18, 19), (21, 22), (28, 29)]
    );
}

#[test]
fn repeat_mapping_exactly_merges_residues_touching_across_cycles() {
    let transform = GroupTimeTransform::new(0, Some(RepeatRange::new(0, 10).unwrap()));
    let spans = local_spans_to_parent(&[range(0, 1), range(9, 10)], transform, 30).unwrap();
    assert_eq!(
        tuple_ranges(&spans),
        vec![(0, 1), (9, 11), (19, 21), (29, 30)]
    );
}

#[test]
fn repeat_output_is_bounded_and_conservative_for_long_timelines() {
    let transform = GroupTimeTransform::new(0, Some(RepeatRange::new(0, 2).unwrap()));
    let spans = local_spans_to_parent(&[range(0, 1)], transform, 3000).unwrap();
    assert!(spans.len() <= MAX_REPEAT_PARENT_SPANS);
    for parent in (0..3000).step_by(2) {
        assert!(
            inside_any(&spans, parent),
            "repeated dirty frame {parent} omitted from bounded spans"
        );
    }

    let continuous = local_spans_to_parent(
        &[range(0, 1)],
        GroupTimeTransform::new(0, Some(RepeatRange::new(0, 1).unwrap())),
        3_000_000,
    )
    .unwrap();
    assert_eq!(tuple_ranges(&continuous), vec![(0, 3_000_000)]);
}

#[test]
fn keyframe_move_inputs_are_validated() {
    let keys = [(2, 0.0), (8, 1.0)];
    assert!(moved_keyframe_spans(&keys, 1, 5, 0)
        .unwrap_err()
        .contains("timeline"));
    assert!(moved_keyframe_spans(&keys, 2, 5, 12)
        .unwrap_err()
        .contains("key index"));
    assert!(moved_keyframe_spans(&keys, 1, 12, 12)
        .unwrap_err()
        .contains("outside"));
    assert!(moved_keyframe_spans(&keys, 1, 2, 12)
        .unwrap_err()
        .contains("collides"));
    assert!(moved_keyframe_spans(&[(2, f64::NAN)], 0, 4, 12)
        .unwrap_err()
        .contains("finite"));
    assert!(
        local_spans_to_parent(&[range(0, 1)], GroupTimeTransform::new(0, None), 0)
            .unwrap_err()
            .contains("parent frames")
    );
}
