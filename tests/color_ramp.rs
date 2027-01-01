use flash_render::color::sample_ramp;

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 128];

#[test]
fn endpoints_reproduce_exact_colors_and_finite_outside_positions_clamp() {
    let stops = [(0.2, RED), (0.8, BLUE)];
    for position in [-1.0, 0.0, 0.2] {
        assert_eq!(
            sample_ramp(&stops, position).unwrap(),
            RED,
            "position {position}"
        );
    }
    for position in [0.8, 1.0, 2.0] {
        assert_eq!(
            sample_ramp(&stops, position).unwrap(),
            BLUE,
            "position {position}"
        );
    }
}

#[test]
fn black_white_midpoint_uses_known_linear_light_value() {
    let stops = [(0.0, BLACK), (1.0, WHITE)];
    assert_eq!(sample_ramp(&stops, 0.5).unwrap(), [188, 188, 188, 255]);
}

#[test]
fn alpha_interpolates_linearly_instead_of_using_srgb_curve() {
    let transparent_black = [0, 0, 0, 0];
    let opaque_black = [0, 0, 0, 255];
    let stops = [(0.0, transparent_black), (1.0, opaque_black)];
    assert_eq!(sample_ramp(&stops, 0.25).unwrap(), [0, 0, 0, 64]);
    assert_eq!(sample_ramp(&stops, 0.5).unwrap(), [0, 0, 0, 128]);
    assert_eq!(sample_ramp(&stops, 0.75).unwrap(), [0, 0, 0, 191]);
}

#[test]
fn interior_stop_selects_the_correct_segment() {
    let stops = [(0.0, BLACK), (0.5, WHITE), (1.0, BLACK)];
    assert_eq!(sample_ramp(&stops, 0.25).unwrap(), [188, 188, 188, 255]);
    assert_eq!(sample_ramp(&stops, 0.5).unwrap(), WHITE);
    assert_eq!(sample_ramp(&stops, 0.75).unwrap(), [188, 188, 188, 255]);
}

#[test]
fn rejects_unsorted_or_duplicate_stop_positions() {
    for stops in [[(0.5, BLACK), (0.5, WHITE)], [(0.75, BLACK), (0.25, WHITE)]] {
        let err = sample_ramp(&stops, 0.5).expect_err("unsorted stops must fail");
        assert!(err.contains("strictly increase"), "unexpected error: {err}");
    }
}

#[test]
fn rejects_missing_nonfinite_and_out_of_range_stop_positions() {
    let err = sample_ramp(&[(0.0, BLACK)], 0.0).expect_err("one stop must fail");
    assert!(err.contains("at least 2"), "unexpected error: {err}");
    let err = sample_ramp(&[], 0.0).expect_err("empty stops must fail");
    assert!(err.contains("at least 2"), "unexpected error: {err}");

    for position in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let stops = [(0.0, BLACK), (position, WHITE)];
        let err = sample_ramp(&stops, 0.5).expect_err("nonfinite stop must fail");
        assert!(err.contains("finite"), "unexpected error: {err}");
    }
    for position in [-1e-12, 1.0000000000001] {
        let stops = [(0.0, BLACK), (position, WHITE)];
        let err = sample_ramp(&stops, 0.5).expect_err("out-of-range stop must fail");
        assert!(err.contains("outside 0.0..=1.0"), "unexpected error: {err}");
    }
}

#[test]
fn rejects_nonfinite_sample_position_boundary_case() {
    let stops = [(0.0, BLACK), (1.0, WHITE)];
    for position in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = sample_ramp(&stops, position).expect_err("nonfinite sample must fail");
        assert!(
            err.contains("sample position") && err.contains("finite"),
            "unexpected error: {err}"
        );
    }
}
