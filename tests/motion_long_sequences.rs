use flash_render::motion::FrameClock;

const TEN_MINUTES_SECONDS: u32 = 600;

#[test]
fn ten_minute_final_timestamps_are_exact_at_common_rates() {
    for (fps, frames, final_timestamp) in [
        (24, 14_400, 599.9583333333334),
        (30, 18_000, 599.9666666666667),
        (60, 36_000, 599.9833333333333),
    ] {
        let clock = FrameClock::new(fps, frames).unwrap();
        assert_eq!(clock.frame_count(), fps * TEN_MINUTES_SECONDS);
        assert_eq!(clock.duration_seconds(), 600.0);
        assert_eq!(clock.time_seconds(frames - 1).unwrap(), final_timestamp);
        assert!(
            clock.time_seconds(frames).is_err(),
            "the first frame after ten minutes must be outside the clock at {fps} fps"
        );
    }
}

#[test]
fn streaming_every_long_sequence_frame_uses_constant_state() {
    for (fps, frames, final_timestamp) in [
        (24, 14_400, 599.9583333333334),
        (30, 18_000, 599.9666666666667),
        (60, 36_000, 599.9833333333333),
    ] {
        let clock = FrameClock::new(fps, frames).unwrap();
        let mut visited = 0_u32;
        let mut timestamp = 0.0;
        for frame in 0..clock.frame_count() {
            timestamp = clock.time_seconds(frame).unwrap();
            visited += 1;
        }
        assert_eq!(visited, frames);
        assert_eq!(timestamp, final_timestamp);
    }
}
