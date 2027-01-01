use flash_render::color::{parse_hex, premultiply_alpha, unpremultiply_alpha};

#[test]
fn parses_rgb_and_rgba_hex_as_straight_rgba() {
    assert_eq!(parse_hex("#336699").unwrap(), [0x33, 0x66, 0x99, 255]);
    assert_eq!(parse_hex("#33669980").unwrap(), [0x33, 0x66, 0x99, 128]);
    assert_eq!(parse_hex("#A1b2C3d4").unwrap(), [0xa1, 0xb2, 0xc3, 0xd4]);
}

#[test]
fn rejects_invalid_hex_without_panicking() {
    for input in [
        "",
        "336699",
        "#12345",
        "#1234567",
        "#123456789",
        "#12x456",
        "#1234567z",
        "#１２３４５６",
    ] {
        let err = parse_hex(input).expect_err("invalid hex must fail");
        assert!(err.contains("hex"), "error for {input:?}: {err}");
    }
}

#[test]
fn opaque_rgb_round_trips_through_alpha_representations() {
    for color in [[0, 0, 0, 255], [255, 255, 255, 255], [51, 102, 153, 255]] {
        let premultiplied = premultiply_alpha(color);
        assert_eq!(premultiplied, color);
        assert_eq!(unpremultiply_alpha(premultiplied).unwrap(), color);
    }
}

#[test]
fn alpha_endpoints_use_canonical_transparent_black() {
    assert_eq!(premultiply_alpha([200, 100, 50, 0]), [0, 0, 0, 0]);
    assert_eq!(unpremultiply_alpha([0, 0, 0, 0]).unwrap(), [0, 0, 0, 0]);
    assert_eq!(
        unpremultiply_alpha(premultiply_alpha([0, 0, 0, 255])).unwrap(),
        [0, 0, 0, 255]
    );
}

#[test]
fn half_alpha_reference_rounds_to_nearest_integer() {
    let straight = [128, 64, 255, 128];
    let premultiplied = premultiply_alpha(straight);
    assert_eq!(premultiplied, [64, 32, 128, 128]);
    assert_eq!(unpremultiply_alpha(premultiplied).unwrap(), straight);
}

#[test]
fn rejects_impossible_premultiplied_colors() {
    let err = unpremultiply_alpha([128, 0, 0, 127]).expect_err("channel above alpha must fail");
    assert!(err.contains("exceeds alpha"), "unexpected error: {err}");

    let err = unpremultiply_alpha([1, 0, 0, 0]).expect_err("nonzero zero-alpha color must fail");
    assert!(err.contains("zero-alpha"), "unexpected error: {err}");
}
