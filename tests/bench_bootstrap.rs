use flash_render::bench::{bootstrap_checksum, fnv1a64_update, measure_bootstrap, FNV1A64_OFFSET};

#[test]
fn checksum_is_stable_for_canonical_bootstrap() {
    let (len, checksum) = bootstrap_checksum().unwrap();
    assert_eq!(len, 160 * 90 * 24 * 4);
    assert_eq!(checksum, 0xa5d18db091fca725);
}

#[test]
fn fnv1a64_matches_reference_values() {
    assert_eq!(fnv1a64_update(FNV1A64_OFFSET, b""), FNV1A64_OFFSET);
    assert_eq!(fnv1a64_update(FNV1A64_OFFSET, b"a"), 0xaf63dc4c8601ec8c);
}

#[test]
fn measurement_records_required_baseline_fields() {
    let report = measure_bootstrap(3).unwrap();
    assert_eq!(report.width(), 160);
    assert_eq!(report.height(), 90);
    assert_eq!(report.frames(), 24);
    assert_eq!(report.repeats(), 3);
    assert_eq!(report.checksum_hex(), "a5d18db091fca725");
}

#[test]
fn zero_repeat_count_is_rejected() {
    let err = measure_bootstrap(0).expect_err("zero repeats must fail");
    assert!(err.contains("repeats"), "unexpected error: {err}");
}
