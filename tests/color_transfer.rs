use flash_render::color::{
    linear_to_srgb_u8, srgb_u8_to_linear, SRGB_DECODE_THRESHOLD, SRGB_ENCODE_THRESHOLD,
};

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn decode_threshold_switches_at_standard_srgb_boundary() {
    assert!(10.0 / 255.0 < SRGB_DECODE_THRESHOLD);
    assert!(11.0 / 255.0 > SRGB_DECODE_THRESHOLD);
    assert_close(srgb_u8_to_linear(10), 0.003035269835488375);
    assert_close(srgb_u8_to_linear(11), 0.003346535763899161);
    assert_close(srgb_u8_to_linear(128), 0.215860500113899);
}

#[test]
fn encode_threshold_uses_linear_segment_then_power_curve() {
    assert_eq!(linear_to_srgb_u8(0.003).unwrap(), 10);
    assert_eq!(linear_to_srgb_u8(SRGB_ENCODE_THRESHOLD).unwrap(), 10);
    assert_eq!(linear_to_srgb_u8(0.0032).unwrap(), 11);
    assert_eq!(linear_to_srgb_u8(0.5).unwrap(), 188);
}

#[test]
fn all_256_grayscale_values_round_trip_and_stay_monotonic() {
    let mut previous = -1.0f64;
    for value in 0u8..=255 {
        let linear = srgb_u8_to_linear(value);
        assert!(
            linear > previous,
            "linear decode must be strictly increasing at {value}"
        );
        assert!(
            (0.0..=1.0).contains(&linear),
            "linear value outside range at {value}: {linear}"
        );
        assert_eq!(
            linear_to_srgb_u8(linear).unwrap(),
            value,
            "grayscale round trip failed at {value}"
        );
        previous = linear;
    }
}

#[test]
fn endpoints_and_threshold_constants_are_exact() {
    assert_eq!(srgb_u8_to_linear(0), 0.0);
    assert_eq!(srgb_u8_to_linear(255), 1.0);
    assert_eq!(linear_to_srgb_u8(0.0).unwrap(), 0);
    assert_eq!(linear_to_srgb_u8(1.0).unwrap(), 255);
    assert_eq!(SRGB_DECODE_THRESHOLD, 0.04045);
    assert_eq!(SRGB_ENCODE_THRESHOLD, 0.0031308);
}

#[test]
fn rejects_nonfinite_and_out_of_range_linear_values() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = linear_to_srgb_u8(value).expect_err("nonfinite input must fail");
        assert!(err.contains("finite"), "unexpected error: {err}");
    }
    for value in [-1e-12, -1.0, 1.0000000000001, 2.0] {
        let err = linear_to_srgb_u8(value).expect_err("out-of-range input must fail");
        assert!(
            err.contains("linear") && err.contains("0.0..=1.0"),
            "unexpected error: {err}"
        );
    }
}
