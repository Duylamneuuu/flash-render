use flash_render::color::{contrast_ratio, relative_luminance};

const BLACK: [u8; 4] = [0, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn black_white_pair_has_known_maximum_wcag_contrast() {
    assert_close(contrast_ratio(BLACK, WHITE).unwrap(), 21.0);
    assert_close(contrast_ratio(WHITE, BLACK).unwrap(), 21.0);
}

#[test]
fn equal_color_pairs_have_minimum_contrast() {
    for color in [BLACK, WHITE, [12, 34, 56, 255], [255, 0, 128, 255]] {
        assert_close(contrast_ratio(color, color).unwrap(), 1.0);
    }
}

#[test]
fn relative_luminance_uses_standard_rgb_weights() {
    assert_eq!(relative_luminance([0, 0, 0]), 0.0);
    assert_close(relative_luminance([255, 255, 255]), 1.0);
    assert_close(
        relative_luminance([255, 0, 0])
            + relative_luminance([0, 255, 0])
            + relative_luminance([0, 0, 255]),
        1.0,
    );
}

#[test]
fn contrast_ratio_is_symmetric_and_bounded_for_opaque_pairs() {
    let foreground = [20, 80, 140, 255];
    let background = [240, 230, 200, 255];
    assert_close(
        contrast_ratio(foreground, background).unwrap(),
        contrast_ratio(background, foreground).unwrap(),
    );
    for pair in [
        (BLACK, BLACK),
        (BLACK, WHITE),
        ([1, 2, 3, 255], [250, 240, 230, 255]),
    ] {
        let ratio = contrast_ratio(pair.0, pair.1).unwrap();
        assert!(
            (1.0..=21.0).contains(&ratio),
            "ratio outside WCAG bounds: {ratio}"
        );
    }
}

#[test]
fn any_transparency_is_flagged_as_unknown_contrast_boundary() {
    for (name, foreground, background) in [
        ("foreground", [0, 0, 0, 254], WHITE),
        ("background", BLACK, [255, 255, 255, 254]),
        ("foreground", [0, 0, 0, 0], WHITE),
    ] {
        let err = contrast_ratio(foreground, background).expect_err("transparency must fail");
        assert!(
            err.contains(name) && err.contains("unknown") && err.contains("opaque"),
            "unexpected error for {name}: {err}"
        );
    }
}
