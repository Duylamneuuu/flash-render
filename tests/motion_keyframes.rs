use flash_render::motion::{sample, snap_rect_origin, snap_rect_origin_track, FrameClock};

#[test]
fn frame_clock_counts_exact_frames_at_common_rates() {
    for fps in [24, 30, 60] {
        let clock = FrameClock::new(fps, fps).unwrap();
        assert_eq!(clock.fps(), fps);
        assert_eq!(clock.frame_count(), fps);
        assert_eq!(clock.duration_seconds(), 1.0);
        assert_eq!(clock.time_seconds(0).unwrap(), 0.0);
        assert_eq!(
            clock.time_seconds(fps - 1).unwrap(),
            f64::from(fps - 1) / f64::from(fps)
        );
        assert!(clock.time_seconds(fps).is_err());
    }
}

#[test]
fn frame_clock_rejects_invalid_rates_counts_and_frames() {
    assert!(FrameClock::new(0, 24).unwrap_err().contains("fps"));
    assert!(FrameClock::new(241, 24).unwrap_err().contains("fps"));
    assert!(FrameClock::new(24, 0).unwrap_err().contains("frames"));
    let err = FrameClock::new(24, 24)
        .unwrap()
        .validate_frame(24)
        .unwrap_err();
    assert!(err.contains("frame"), "unexpected error: {err}");
}

#[test]
fn two_key_track_hits_both_endpoints() {
    let keys = [(0, 10.0), (23, 50.0)];
    assert_eq!(sample(&keys, 0).unwrap(), 10.0);
    assert_eq!(sample(&keys, 23).unwrap(), 50.0);
}

#[test]
fn linear_track_interpolates_and_clamps_outside_keys() {
    let keys = [(5, 100.0), (15, 200.0)];
    assert_eq!(sample(&keys, 0).unwrap(), 100.0);
    assert_eq!(sample(&keys, 10).unwrap(), 150.0);
    assert_eq!(sample(&keys, 16).unwrap(), 200.0);
}

#[test]
fn sampling_rejects_empty_non_increasing_and_nonfinite_tracks() {
    assert!(sample(&[], 0).unwrap_err().contains("keys"));
    assert!(sample(&[(1, 0.0), (1, 2.0)], 1)
        .unwrap_err()
        .contains("greater"));
    assert!(sample(&[(0, 0.0), (2, f64::NAN)], 1)
        .unwrap_err()
        .contains("finite"));
    assert!(sample(&[(0, f64::INFINITY)], 0)
        .unwrap_err()
        .contains("finite"));
}

#[test]
fn clocked_sample_validates_frame_before_sampling() {
    let clock = FrameClock::new(24, 24).unwrap();
    assert_eq!(clock.sample(&[(0, 1.0), (23, 2.0)], 23).unwrap(), 2.0);
    assert!(clock.sample(&[(0, 1.0)], 24).is_err());
}

#[test]
fn rect_origin_snapping_rounds_down_and_rejects_unrepresentable_values() {
    assert_eq!(snap_rect_origin(2.75).unwrap(), 2);
    assert_eq!(snap_rect_origin(-0.25).unwrap(), -1);
    assert_eq!(snap_rect_origin(-1.0).unwrap(), -1);
    assert!(snap_rect_origin(f64::NAN).is_err());
    assert!(snap_rect_origin(f64::from(i32::MAX) + 1.0).is_err());
    assert!(snap_rect_origin(f64::from(i32::MIN) - 0.5).is_err());
}

#[test]
fn interior_keyframe_returns_stored_value_exactly() {
    let keys = [(0, 0.0), (3, 0.1), (6, 0.2)];
    assert_eq!(sample(&keys, 3).unwrap(), 0.1);
    assert_eq!(snap_rect_origin_track(&keys, 3).unwrap(), 0);
}

#[test]
fn integer_keyframe_sample_stays_exact_at_regression_point() {
    let keys = [(0, 1.0), (3, 25.0)];
    let value = sample(&keys, 1).unwrap();
    assert_eq!(value, 9.0);
    assert_eq!(snap_rect_origin(value).unwrap(), 9);
    assert_eq!(snap_rect_origin_track(&keys, 1).unwrap(), 9);
}

#[test]
fn integer_origin_track_uses_exact_floor_near_large_integer_boundary() {
    let keys = [(0, 1_000_000_000.0), (4_000_000_000, 1_000_000_001.0)];
    assert_eq!(
        snap_rect_origin_track(&keys, 3_999_999_999).unwrap(),
        1_000_000_000
    );
}

#[test]
fn integer_origin_track_rounds_negative_values_down() {
    let keys = [(0, -1.0), (3, 2.0)];
    assert_eq!(sample(&keys, 1).unwrap(), 0.0);
    assert_eq!(snap_rect_origin_track(&keys, 1).unwrap(), 0);
    let descending = [(0, 2.0), (3, -1.0)];
    assert_eq!(sample(&descending, 1).unwrap(), 1.0);
    assert_eq!(snap_rect_origin_track(&descending, 1).unwrap(), 1);
}
