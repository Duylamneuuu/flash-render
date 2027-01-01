use flash_render::canvas::{
    estimate_render_memory, frame_byte_len, validate_render_memory_budget, Frame, MAX_PIXELS,
};

#[test]
fn frame_byte_len_matches_allocation_layout_at_maximum_boundary_without_allocating() {
    assert_eq!(frame_byte_len(8192, 2048).unwrap(), 67_108_864);
    assert_eq!(8192_u64 * 2048, MAX_PIXELS);

    let err = frame_byte_len(8192, 2049).expect_err("one pixel over the cap must fail");
    assert!(err.contains("pixels"), "unexpected error: {err}");
}

#[test]
fn streaming_estimate_counts_inflight_output_and_per_worker_scratch_once() {
    let estimate = estimate_render_memory(2, 3, 10, 4, 3, 2).unwrap();
    assert_eq!(estimate.frame_bytes, 24);
    assert_eq!(estimate.in_flight_frames, 3);
    assert_eq!(estimate.active_workers, 3);
    assert_eq!(estimate.frame_slots, 9);
    assert_eq!(estimate.total_bytes, 216);
}

#[test]
fn short_scene_caps_configured_workers_and_inflight_capacity() {
    let estimate = estimate_render_memory(2, 2, 2, 8, usize::MAX, 1).unwrap();
    assert_eq!(estimate.in_flight_frames, 2);
    assert_eq!(estimate.active_workers, 2);
    assert_eq!(estimate.frame_slots, 4);
    assert_eq!(estimate.total_bytes, 64);
}

#[test]
fn exact_budget_boundary_passes_and_one_byte_less_fails_before_workers() {
    let valid = validate_render_memory_budget(2, 3, 10, 4, 3, 2, 216).unwrap();
    assert_eq!(valid.total_bytes, 216);

    let err = validate_render_memory_budget(2, 3, 10, 4, 3, 2, 215)
        .expect_err("one byte under budget must fail");
    assert!(
        err.contains("exceeds configured budget"),
        "missing budget diagnostic: {err}"
    );
    assert!(
        err.contains("before spawning workers"),
        "missing fail-fast diagnostic: {err}"
    );
}

#[test]
fn invalid_scene_shape_and_schedule_are_rejected_before_any_allocation() {
    for args in [
        (0, 3, 10, 4, 3, 2),
        (2, 0, 10, 4, 3, 2),
        (2, 3, 0, 4, 3, 2),
        (2, 3, 10, 0, 3, 2),
        (2, 3, 10, 4, 0, 2),
    ] {
        assert!(
            estimate_render_memory(args.0, args.1, args.2, args.3, args.4, args.5).is_err(),
            "arguments {args:?} must fail"
        );
    }
}

#[test]
fn huge_schedules_are_checked_exactly_and_scratch_overflow_is_an_error() {
    let err = estimate_render_memory(1, 1, 1, 1, 1, usize::MAX)
        .expect_err("scratch multiplication overflow must fail");
    assert!(err.contains("overflow"), "unexpected error: {err}");

    let estimate = estimate_render_memory(8192, 2048, u32::MAX, usize::MAX, usize::MAX, 2).unwrap();
    let expected_slots = u128::from(estimate.in_flight_frames as u64)
        + u128::from(estimate.active_workers as u64) * 2;
    assert_eq!(estimate.frame_slots as u128, expected_slots);
    assert_eq!(
        estimate.total_bytes as u128,
        expected_slots * estimate.frame_bytes as u128,
        "large estimates must be exact rather than wrapped"
    );
}

#[test]
fn estimator_validation_matches_frame_constructor_without_large_allocation() {
    for (width, height) in [(0, 1), (1, 0), (8193, 1), (8192, 2049)] {
        let estimate_err =
            frame_byte_len(width, height).expect_err("estimate validation must fail");
        let frame_err = Frame::new(width, height).expect_err("frame validation must fail");
        assert_eq!(estimate_err, frame_err);
    }
}
