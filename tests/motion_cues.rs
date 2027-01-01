use flash_render::motion::timeline_cues;

#[test]
fn always_includes_start_and_last_frame() {
    assert_eq!(timeline_cues(24, &[]).unwrap(), vec![0, 23]);
    assert_eq!(timeline_cues(1, &[]).unwrap(), vec![0]);
}

#[test]
fn sorts_and_deduplicates_coincident_cues() {
    let cues = timeline_cues(60, &[30, 12, 30, 0, 59, 12, 45]).unwrap();
    assert_eq!(cues, vec![0, 12, 30, 45, 59]);
}

#[test]
fn endpoint_candidates_do_not_duplicate_required_endpoints() {
    assert_eq!(timeline_cues(3, &[2, 0, 1, 2]).unwrap(), vec![0, 1, 2]);
}

#[test]
fn rejects_out_of_range_candidate_with_index_and_field_context() {
    let err = timeline_cues(10, &[4, 10]).unwrap_err();
    assert!(err.contains("index 1"), "unexpected error: {err}");
    assert!(err.contains("outside 0..=9"), "unexpected error: {err}");

    let err = timeline_cues(2, &[u32::MAX]).unwrap_err();
    assert!(err.contains("outside"), "unexpected error: {err}");
}

#[test]
fn rejects_empty_timeline_before_reading_candidates() {
    let err = timeline_cues(0, &[0]).unwrap_err();
    assert!(
        err.contains("frames must be greater than zero"),
        "unexpected error: {err}"
    );
}
