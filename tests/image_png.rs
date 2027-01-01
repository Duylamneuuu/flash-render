use flash_render::image::decode_png_rgba;

const RGBA_2X1: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 244, 34, 127, 138, 0, 0, 0, 17, 73, 68, 65, 84, 120, 218, 99, 248, 207, 192, 208, 192,
    192, 240, 159, 1, 0, 12, 127, 2, 127, 245, 85, 174, 130, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
    96, 130,
];

const RGB_1X1: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0,
    0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 218, 99, 96, 100, 98, 6, 0, 0, 14,
    0, 7, 233, 146, 55, 212, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const GRAY_ALPHA_1X1: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 96, 87, 4, 0, 0, 50, 0, 41,
    205, 64, 179, 19, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const WIDTH_8193: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 32, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 153, 137, 75, 94, 0, 0, 0, 8, 73, 68, 65, 84, 120, 218, 3, 0, 0, 0, 0, 1, 111, 221, 201,
    145, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

const PIXELS_4096X4097: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 16, 0, 0, 0, 16, 1, 8, 6,
    0, 0, 0, 57, 255, 247, 178, 0, 0, 0, 8, 73, 68, 65, 84, 120, 218, 3, 0, 0, 0, 0, 1, 111, 221,
    201, 145, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

#[test]
fn decodes_rgba_alpha_bytes() {
    let frame = decode_png_rgba(RGBA_2X1).unwrap();
    assert_eq!(frame.width(), 2);
    assert_eq!(frame.height(), 1);
    assert_eq!(frame.pixel(0, 0), Some(&[255, 0, 0, 128][..]));
    assert_eq!(frame.pixel(1, 0), Some(&[0, 0, 255, 0][..]));
}

#[test]
fn expands_rgb_and_grayscale_alpha_to_rgba() {
    let rgb = decode_png_rgba(RGB_1X1).unwrap();
    assert_eq!(rgb.pixel(0, 0), Some(&[1, 2, 3, 255][..]));

    let gray_alpha = decode_png_rgba(GRAY_ALPHA_1X1).unwrap();
    assert_eq!(gray_alpha.pixel(0, 0), Some(&[7, 7, 7, 33][..]));
}

#[test]
fn rejects_corrupt_input_without_panicking() {
    assert!(decode_png_rgba(&[])
        .expect_err("empty input must fail")
        .contains("png input"));
    assert!(decode_png_rgba(&RGBA_2X1[..24])
        .expect_err("truncated input must fail")
        .contains("png"));

    let mut bad_crc = RGBA_2X1.to_vec();
    let index = bad_crc.len() - 17;
    bad_crc[index] ^= 1;
    assert!(decode_png_rgba(&bad_crc)
        .expect_err("bad CRC must fail")
        .contains("png"));
}

#[test]
fn rejects_excessive_decoded_dimensions_before_allocation() {
    let err = decode_png_rgba(WIDTH_8193).expect_err("oversized axis must fail");
    assert!(
        err.contains("png width") && err.contains("exceeds maximum"),
        "unexpected error: {err}"
    );

    let err = decode_png_rgba(PIXELS_4096X4097).expect_err("oversized pixel count must fail");
    assert!(
        err.contains("png pixels") && err.contains("exceeds maximum"),
        "unexpected error: {err}"
    );
}
