use flash_render::canvas::MAX_AXIS;
use flash_render::image::{
    decode_png_rgba, downsample_preview_rgba, scale_nearest_rgba, ImageAssetCache, ScaledImageCache,
};
use png::{BitDepth, ColorType};
use std::fs;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

const RELEASE_FIXTURES: &str = include_str!("../fixtures/image/release-fixtures.tsv");
static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

fn hex_bytes(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0, "hex fixture length must be even");
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn rows<'a>(kind: &str) -> Vec<Vec<&'a str>> {
    RELEASE_FIXTURES
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::split_whitespace)
        .map(Iterator::collect::<Vec<_>>)
        .filter(|fields| fields.first() == Some(&kind))
        .collect()
}

fn png_color_type(value: &str) -> ColorType {
    match value {
        "rgba" => ColorType::Rgba,
        "rgb" => ColorType::Rgb,
        "grayscale" => ColorType::Grayscale,
        "grayscale-alpha" => ColorType::GrayscaleAlpha,
        other => panic!("unsupported fixture color type {other}"),
    }
}

fn encode_png(width: u32, height: u32, color_type: ColorType, payload: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, width, height);
        encoder.set_color(color_type);
        encoder.set_depth(BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(payload).unwrap();
    }
    encoded
}

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "flash image release {} {name} {}",
        process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("assets")).unwrap();
    root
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

#[test]
fn decode_fixture_table_preserves_canonical_rgba_alpha() {
    let decode_rows = rows("decode");
    assert_eq!(decode_rows.len(), 4);
    for fields in decode_rows {
        assert_eq!(fields.len(), 7, "malformed decode row {fields:?}");
        let (name, color_type, width, height) = (
            fields[1],
            png_color_type(fields[2]),
            fields[3].parse::<u32>().unwrap(),
            fields[4].parse::<u32>().unwrap(),
        );
        let payload = hex_bytes(fields[5]);
        let expected = hex_bytes(fields[6]);
        let png = encode_png(width, height, color_type, &payload);
        let frame = decode_png_rgba(&png).unwrap();
        assert_eq!((frame.width(), frame.height()), (width, height), "{name}");
        assert_eq!(frame.bytes(), expected.as_slice(), "{name}");
    }
}

#[test]
fn project_import_decode_to_scaled_export_bytes_matches_fixtures() {
    let scale_rows = rows("scale");
    assert_eq!(scale_rows.len(), 3);
    let root = temp_root("scaled export");
    let mut cache = ScaledImageCache::new(&root, 4096).unwrap();

    for (index, fields) in scale_rows.iter().enumerate() {
        assert_eq!(fields.len(), 8, "malformed scale row {fields:?}");
        let name = fields[1];
        let source_width = fields[2].parse::<u32>().unwrap();
        let source_height = fields[3].parse::<u32>().unwrap();
        let output_width = fields[4].parse::<u32>().unwrap();
        let output_height = fields[5].parse::<u32>().unwrap();
        let source = hex_bytes(fields[6]);
        let expected = hex_bytes(fields[7]);
        assert_eq!(
            source.len(),
            source_width as usize * source_height as usize * 4,
            "{name} source byte length"
        );
        assert_eq!(
            expected.len(),
            output_width as usize * output_height as usize * 4,
            "{name} expected byte length"
        );

        let png = encode_png(source_width, source_height, ColorType::Rgba, &source);
        if index == 0 {
            fs::write(root.join("assets/corner.png"), &png).unwrap();
            let exported = cache
                .scaled_png_cached("assets/corner.png", output_width, output_height)
                .unwrap();
            assert_eq!(&*exported, expected.as_slice(), "{name} cached import");
            let repeated = cache
                .scaled_png_cached("assets/corner.png", output_width, output_height)
                .unwrap();
            assert_eq!(&*repeated, expected.as_slice(), "{name} repeated import");
        }

        let decoded = decode_png_rgba(&png).unwrap();
        let scaled = scale_nearest_rgba(
            decoded.bytes(),
            decoded.width(),
            decoded.height(),
            output_width,
            output_height,
        )
        .unwrap();
        assert_eq!(scaled, expected, "{name} decoded export bytes");
    }

    fs::remove_dir_all(root).unwrap();
}

#[test]
fn preview_fixture_table_locks_alpha_edges_and_checkerboard() {
    let preview_rows = rows("preview");
    assert_eq!(preview_rows.len(), 4);
    for fields in preview_rows {
        assert_eq!(fields.len(), 10, "malformed preview row {fields:?}");
        let name = fields[1];
        let source_width = fields[2].parse::<u32>().unwrap();
        let source_height = fields[3].parse::<u32>().unwrap();
        let max_width = fields[4].parse::<u32>().unwrap();
        let max_height = fields[5].parse::<u32>().unwrap();
        let source = hex_bytes(fields[6]);
        let expected_width = fields[7].parse::<u32>().unwrap();
        let expected_height = fields[8].parse::<u32>().unwrap();
        let expected = hex_bytes(fields[9]);
        let preview =
            downsample_preview_rgba(&source, source_width, source_height, max_width, max_height)
                .unwrap();
        assert_eq!(
            (preview.width(), preview.height()),
            (expected_width, expected_height),
            "{name} dimensions"
        );
        assert_eq!(preview.pixels(), expected.as_slice(), "{name} pixels");
    }
}

#[test]
fn corrupt_import_and_resource_limit_errors_are_stable() {
    let valid = encode_png(1, 1, ColorType::Rgba, &[9, 8, 7, 6]);
    let corrupt = corrupt_chunk_crc(&valid, b"IDAT");
    let root = temp_root("corrupt import");
    fs::write(root.join("assets/corrupt.png"), corrupt).unwrap();
    let mut cache = ImageAssetCache::new(&root).unwrap();
    let err = cache
        .decode_png_cached("assets/corrupt.png")
        .expect_err("corrupt asset CRC must fail");
    assert!(err.contains("CRC"), "unexpected error: {err}");
    assert_eq!(cache.cached_len(), 0);

    fs::write(root.join("assets/corrupt.png"), valid).unwrap();
    let frame = cache.decode_png_cached("assets/corrupt.png").unwrap();
    assert_eq!(frame.bytes(), &[9, 8, 7, 6]);
    assert_eq!(cache.cached_len(), 1);
    fs::remove_dir_all(root).unwrap();

    let resource_rows = rows("resource-png");
    assert_eq!(resource_rows.len(), 2);
    for fields in resource_rows {
        assert_eq!(fields.len(), 5, "malformed resource row {fields:?}");
        let err =
            decode_png_rgba(&hex_bytes(fields[2])).expect_err("resource-limited PNG must fail");
        assert!(err.contains(fields[3]), "unexpected error: {err}");
        assert!(err.contains(fields[4]), "unexpected error: {err}");
        assert!(err.contains("exceeds maximum"), "unexpected error: {err}");
    }

    let source = [0, 0, 0, 255];
    let err = scale_nearest_rgba(&source, 1, 1, MAX_AXIS + 1, 1)
        .expect_err("oversized scaled output axis must fail");
    assert!(err.contains("output width"), "unexpected error: {err}");
    let err = scale_nearest_rgba(&source, 1, 1, 4096, 4097)
        .expect_err("oversized scaled output pixel count must fail");
    assert!(err.contains("output pixels"), "unexpected error: {err}");
    let err = downsample_preview_rgba(&source, 1, 1, 4096, 4097)
        .expect_err("oversized preview bound pixel count must fail");
    assert!(
        err.contains("preview bound pixels"),
        "unexpected error: {err}"
    );
}
