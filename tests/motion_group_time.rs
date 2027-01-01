use flash_render::motion::{nested_group_local_frame, FrameClock, GroupTimeTransform, RepeatRange};

#[test]
fn nested_positive_delays_are_inactive_until_their_sum() {
    let outer = GroupTimeTransform::new(4, None);
    let inner = GroupTimeTransform::new(3, None);
    let transforms = [outer, inner];

    for frame in 0..7 {
        assert_eq!(
            nested_group_local_frame(&transforms, frame).unwrap(),
            None,
            "frame {frame} must still be inactive"
        );
    }
    assert_eq!(nested_group_local_frame(&transforms, 7).unwrap(), Some(0));
    assert_eq!(nested_group_local_frame(&transforms, 8).unwrap(), Some(1));
    assert_eq!(nested_group_local_frame(&transforms, 20).unwrap(), Some(13));
}

#[test]
fn negative_offsets_shift_local_time_forward_without_wrapping() {
    let transform = GroupTimeTransform::new(-4, None);
    assert_eq!(transform.local_frame(0).unwrap(), Some(4));
    assert_eq!(transform.local_frame(7).unwrap(), Some(11));

    let overflowing = GroupTimeTransform::new(i64::MIN, None);
    let err = overflowing.local_frame(0).unwrap_err();
    assert!(err.contains("outside u32"), "unexpected error: {err}");
}

#[test]
fn repeat_range_uses_exact_modulo_and_final_partial_cycle() {
    let repeat = RepeatRange::new(2, 5).unwrap();
    let transform = GroupTimeTransform::new(0, Some(repeat));
    for (frame, expected) in [
        (0, 0),
        (1, 1),
        (2, 2),
        (3, 3),
        (4, 4),
        (5, 2),
        (6, 3),
        (7, 4),
        (8, 2),
    ] {
        assert_eq!(transform.local_frame(frame).unwrap(), Some(expected));
    }

    // A seven-frame parent timeline ends after local outputs 2 and 3 of the
    // final cycle, so frame 4 of that cycle is never emitted.
    let clock = FrameClock::new(24, 7).unwrap();
    assert!(clock.validate_frame(6).is_ok());
    assert!(clock.validate_frame(7).is_err());
}

#[test]
fn positive_delay_composes_with_repeat_range() {
    let repeat = RepeatRange::new(0, 2).unwrap();
    let transform = GroupTimeTransform::new(4, Some(repeat));
    assert_eq!(transform.local_frame(3).unwrap(), None);
    for (frame, expected) in [(4, 0), (5, 1), (6, 0), (7, 1), (8, 0)] {
        assert_eq!(transform.local_frame(frame).unwrap(), Some(expected));
    }
}

#[test]
fn nested_parent_repeat_can_reactivate_child_delay_each_cycle() {
    let outer = GroupTimeTransform::new(0, Some(RepeatRange::new(0, 4).unwrap()));
    let inner = GroupTimeTransform::new(2, None);
    let transforms = [outer, inner];
    for (frame, expected) in [
        (0, None),
        (1, None),
        (2, Some(0)),
        (3, Some(1)),
        (4, None),
        (5, None),
        (6, Some(0)),
    ] {
        assert_eq!(
            nested_group_local_frame(&transforms, frame).unwrap(),
            expected
        );
    }
}

#[test]
fn zero_duration_and_inverted_repeat_ranges_are_rejected() {
    for (start, end) in [(0, 0), (2, 2), (5, 4)] {
        let err = RepeatRange::new(start, end).unwrap_err();
        assert!(
            err.contains("zero-duration") || err.contains("greater than"),
            "unexpected error for {start}..{end}: {err}"
        );
    }
}

#[test]
fn empty_nested_transform_path_is_identity_boundary_case() {
    assert_eq!(nested_group_local_frame(&[], 17).unwrap(), Some(17));
}
