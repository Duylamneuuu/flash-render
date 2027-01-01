use flash_render::image::decode_png_rgba;
use png::{BitDepth, ColorType, ScaledFloat, SrgbRenderingIntent};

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

fn encode_png(
    width: u32,
    height: u32,
    color_type: ColorType,
    bit_depth: BitDepth,
    pixels: &[u8],
    customize: impl FnOnce(&mut png::Encoder<'_, &mut Vec<u8>>),
) -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(color_type);
        encoder.set_depth(bit_depth);
        customize(&mut encoder);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels).unwrap();
    }
    encoded
}

fn corrupt_chunk_crc(input: &[u8], chunk_type: &[u8; 4]) -> Vec<u8> {
    let mut output = input.to_vec();
    let mut offset = 8;
    while offset + 12 <= output.len() {
        let length = u32::from_be_bytes([
            output[offset],
            output[offset + 1],
            output[offset + 2],
            output[offset + 3],
        ]) as usize;
        if output[offset + 4..offset + 8] == *chunk_type {
            let crc_index = offset + 8 + length;
            output[crc_index] ^= 1;
            return output;
        }
        offset += 12 + length;
    }
    panic!("chunk not present in test PNG");
}

fn crc32_test(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xedb8_8320
            };
        }
    }
    !crc
}

fn insert_chunk_before_idat(input: &[u8], chunk_type: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut offset = 8;
    while offset + 12 <= input.len() {
        let length = u32::from_be_bytes([
            input[offset],
            input[offset + 1],
            input[offset + 2],
            input[offset + 3],
        ]) as usize;
        if input[offset + 4..offset + 8] == *b"IDAT" {
            break;
        }
        offset += 12 + length;
    }

    let mut chunk = Vec::new();
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(chunk_type);
    chunk.extend_from_slice(data);
    let mut crc_input = chunk_type.to_vec();
    crc_input.extend_from_slice(data);
    chunk.extend_from_slice(&crc32_test(&crc_input).to_be_bytes());

    let mut output = input.to_vec();
    output.splice(offset..offset, chunk);
    output
}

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

#[test]
fn decodes_palette_transparency_and_rejects_trns_crc_corruption() {
    let png = encode_png(
        2,
        1,
        ColorType::Indexed,
        BitDepth::Eight,
        &[0, 1],
        |encoder| {
            encoder.set_palette(vec![255, 0, 0, 0, 255, 0]);
            encoder.set_trns(vec![128, 255]);
        },
    );
    let frame = decode_png_rgba(&png).unwrap();
    assert_eq!(frame.pixel(0, 0), Some(&[255, 0, 0, 128][..]));
    assert_eq!(frame.pixel(1, 0), Some(&[0, 255, 0, 255][..]));

    let corrupt = corrupt_chunk_crc(&png, b"tRNS");
    let err = decode_png_rgba(&corrupt).expect_err("corrupt tRNS CRC must fail");
    assert!(
        err.contains("tRNS") && err.contains("CRC"),
        "unexpected error: {err}"
    );
}

#[test]
fn accepts_explicit_srgb_and_rejects_explicit_linear_gamma() {
    let srgb = encode_png(
        1,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[128, 64, 32],
        |encoder| encoder.set_source_srgb(SrgbRenderingIntent::Perceptual),
    );
    let frame = decode_png_rgba(&srgb).unwrap();
    assert_eq!(frame.pixel(0, 0), Some(&[128, 64, 32, 255][..]));

    let linear = encode_png(
        1,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[128, 64, 32],
        |encoder| encoder.set_source_gamma(ScaledFloat::from_scaled(100_000)),
    );
    let err = decode_png_rgba(&linear).expect_err("non-sRGB gamma must fail");
    assert!(
        err.contains("gAMA") && err.contains("sRGB"),
        "unexpected error: {err}"
    );
}

#[test]
fn rejects_animated_png_before_decoding_frames() {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, 1, 1);
        encoder.set_color(ColorType::Grayscale);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_animated(1, 0).unwrap();
        encoder.set_sep_def_img(true).unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[7]).unwrap();
        writer.write_image_data(&[7]).unwrap();
        writer.finish().unwrap();
    }
    let err = decode_png_rgba(&encoded).expect_err("APNG must fail");
    assert!(err.contains("animation"), "unexpected error: {err}");
}

#[test]
fn cicp_takes_precedence_over_fallback_color_metadata() {
    let linear = encode_png(
        1,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[128, 64, 32],
        |encoder| encoder.set_source_gamma(ScaledFloat::from_scaled(100_000)),
    );
    let linear_with_srgb_cicp = insert_chunk_before_idat(&linear, b"cICP", &[1, 13, 0, 1]);
    let frame = decode_png_rgba(&linear_with_srgb_cicp).unwrap();
    assert_eq!(frame.pixel(0, 0), Some(&[128, 64, 32, 255][..]));

    let srgb = encode_png(
        1,
        1,
        ColorType::Rgb,
        BitDepth::Eight,
        &[128, 64, 32],
        |encoder| encoder.set_source_srgb(SrgbRenderingIntent::Perceptual),
    );
    let srgb_with_pq_cicp = insert_chunk_before_idat(&srgb, b"cICP", &[9, 16, 0, 1]);
    let err = decode_png_rgba(&srgb_with_pq_cicp).expect_err("non-sRGB cICP must fail");
    assert!(err.contains("cICP"), "unexpected error: {err}");
}
