use flash_render::blend::{blend, composite_tile, composite_tile_row, BlendMode};

fn scale_opacity(alpha: u8, opacity: u8) -> u8 {
    ((u16::from(alpha) * u16::from(opacity) + 127) / 255) as u8
}

fn scalar_reference_row(
    destination: &[u8],
    source: &[u8],
    opacity: u8,
    mode: BlendMode,
) -> Vec<u8> {
    let mut out = destination.to_vec();
    for index in (0..source.len()).step_by(4) {
        let mut src = [0; 4];
        src.copy_from_slice(&source[index..index + 4]);
        src[3] = scale_opacity(src[3], opacity);
        let mut dst = [0; 4];
        dst.copy_from_slice(&destination[index..index + 4]);
        out[index..index + 4].copy_from_slice(&blend(mode, src, dst));
    }
    out
}

fn mixed_pixels(width: usize, height: usize, salt: usize) -> Vec<u8> {
    let alphas = [0, 1, 2, 127, 128, 254, 255];
    let mut bytes = Vec::new();
    for pixel in 0..width * height {
        let alpha = alphas[(pixel * 3 + salt) % alphas.len()];
        bytes.extend_from_slice(&[
            ((pixel * 37 + salt * 11) % 256) as u8,
            ((pixel * 19 + salt * 7) % 256) as u8,
            ((pixel * 13 + salt * 5) % 256) as u8,
            alpha,
        ]);
    }
    bytes
}

#[test]
fn fast_tile_rows_match_scalar_bytes_across_mixed_alpha_and_tile_boundaries() {
    for width in [1, 2, 3, 4, 5, 7, 8, 9, 16] {
        for mode in [BlendMode::SourceOver, BlendMode::Multiply] {
            for opacity in [0, 1, 2, 127, 255] {
                let row_len = width * 4;
                let source = mixed_pixels(width, 1, width + opacity as usize);
                let destination = mixed_pixels(width, 1, width * 5 + opacity as usize + 3);
                let mut fast = destination.clone();
                composite_tile_row(&mut fast, &source, opacity, mode).unwrap();
                assert_eq!(
                    fast,
                    scalar_reference_row(&destination, &source, opacity, mode),
                    "width {width} row_len {row_len} mode {mode:?} opacity {opacity}"
                );
            }
        }
    }
}

#[test]
fn whole_tiles_match_scalar_rows_across_odd_dimensions() {
    for (width, height) in [(1, 4), (3, 3), (5, 2), (8, 3), (9, 1)] {
        for mode in [BlendMode::SourceOver, BlendMode::Multiply] {
            let source = mixed_pixels(width, height, width * height + 1);
            let destination = mixed_pixels(width, height, width * height + 9);
            let mut fast = destination.clone();
            let pixels =
                composite_tile(&mut fast, &source, width as u32, height as u32, 127, mode).unwrap();
            assert_eq!(pixels, width * height);

            let row_len = width * 4;
            let mut expected = destination.clone();
            for row in 0..height {
                let start = row * row_len;
                let end = start + row_len;
                expected[start..end].copy_from_slice(&scalar_reference_row(
                    &destination[start..end],
                    &source[start..end],
                    127,
                    mode,
                ));
            }
            assert_eq!(fast, expected, "{width}x{height} mode {mode:?}");
        }
    }
}

#[test]
fn uniform_opaque_source_over_row_copies_source_exactly() {
    let source = [9, 8, 7, 255, 6, 5, 4, 255, 3, 2, 1, 255];
    let destination = [200; 12];
    let mut fast = destination;
    assert_eq!(
        composite_tile_row(&mut fast, &source, 255, BlendMode::SourceOver).unwrap(),
        3
    );
    assert_eq!(fast, source);
}

#[test]
fn transparent_source_preserves_destination_except_canonical_transparent_black() {
    let source = [77, 88, 99, 0, 1, 2, 3, 0];
    let destination = [10, 20, 30, 40, 50, 60, 70, 0];
    let mut fast = destination;
    composite_tile_row(&mut fast, &source, 255, BlendMode::SourceOver).unwrap();
    assert_eq!(&fast[..4], &destination[..4]);
    assert_eq!(&fast[4..], &[0, 0, 0, 0]);

    let mut multiply_fast = destination;
    composite_tile_row(&mut multiply_fast, &source, 255, BlendMode::Multiply).unwrap();
    assert_eq!(multiply_fast, fast);
}

#[test]
fn validation_errors_happen_before_any_tile_writes() {
    let source = [1, 2, 3, 255];
    let mut destination = [9, 9, 9, 9];
    let original = destination;
    assert!(composite_tile_row(&mut destination, &[1, 2, 3], 255, BlendMode::SourceOver).is_err());
    assert!(composite_tile_row(
        &mut destination,
        &[1, 2, 3, 4, 5],
        255,
        BlendMode::SourceOver
    )
    .is_err());
    assert_eq!(destination, original);

    assert!(composite_tile(&mut destination, &source, 0, 1, 255, BlendMode::SourceOver).is_err());
    assert!(composite_tile(&mut destination, &source, 1, 0, 255, BlendMode::SourceOver).is_err());
    assert!(composite_tile(&mut destination, &source, 1, 2, 255, BlendMode::SourceOver).is_err());
    assert_eq!(destination, original);
}
