use flash_render::blend::{
    blend, composite_row_clipped, composite_row_mode_clipped, multiply, over, BlendMode,
};

fn bytes(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels.iter().flatten().copied().collect()
}

fn pixel_at(row: &[u8], index: usize) -> [u8; 4] {
    let start = index * 4;
    let mut pixel = [0; 4];
    pixel.copy_from_slice(&row[start..start + 4]);
    pixel
}

#[test]
fn multiply_matches_opaque_and_semitransparent_reference_pixels() {
    assert_eq!(
        multiply([200, 100, 50, 255], [20, 40, 60, 255]),
        [16, 16, 12, 255]
    );
    assert_eq!(
        multiply([200, 100, 50, 128], [20, 40, 60, 128]),
        [78, 52, 41, 192]
    );
    assert_eq!(
        multiply([200, 100, 50, 128], [20, 40, 60, 255]),
        [18, 28, 36, 255]
    );
    assert_eq!(
        multiply([200, 100, 50, 255], [20, 40, 60, 128]),
        [107, 58, 31, 255]
    );
}

#[test]
fn multiply_alpha_boundaries_match_composition_rules() {
    assert_eq!(
        multiply([10, 20, 30, 1], [200, 210, 220, 254]),
        [199, 209, 219, 254]
    );
    assert_eq!(
        multiply([250, 100, 50, 0], [17, 91, 201, 43]),
        [17, 91, 201, 43]
    );
    assert_eq!(multiply([250, 100, 50, 0], [17, 91, 201, 0]), [0, 0, 0, 0]);
    assert_eq!(
        blend(BlendMode::Multiply, [200, 100, 50, 255], [20, 40, 60, 255]),
        multiply([200, 100, 50, 255], [20, 40, 60, 255])
    );
    assert_eq!(
        blend(
            BlendMode::SourceOver,
            [200, 100, 50, 128],
            [20, 40, 60, 128]
        ),
        over([200, 100, 50, 128], [20, 40, 60, 128])
    );
}

#[test]
fn multiply_row_mode_matches_scalar_reference_and_clips() {
    let source_pixels = [[200, 100, 50, 255], [10, 20, 30, 128], [250, 0, 0, 64]];
    let destination_pixels = [
        [1, 2, 3, 4],
        [20, 40, 60, 128],
        [200, 210, 220, 254],
        [5, 6, 7, 8],
    ];
    let source = bytes(&source_pixels);
    let mut destination = bytes(&destination_pixels);

    assert_eq!(
        composite_row_mode_clipped(&mut destination, 1, &source, 255, BlendMode::Multiply).unwrap(),
        3
    );
    assert_eq!(pixel_at(&destination, 0), destination_pixels[0]);
    for x in 1..4 {
        assert_eq!(
            pixel_at(&destination, x),
            multiply(source_pixels[x - 1], destination_pixels[x]),
            "pixel {x}"
        );
    }
}

#[test]
fn isolated_group_opacity_multiplies_overlapping_shapes_once() {
    let red = [220, 30, 20, 128];
    let blue = [20, 40, 220, 128];
    let mut group = vec![0; 12];
    composite_row_clipped(&mut group, 0, &bytes(&[red, red]), 255).unwrap();
    composite_row_clipped(&mut group, 1, &bytes(&[blue, blue]), 255).unwrap();
    assert_eq!(pixel_at(&group, 0), red);
    assert_eq!(pixel_at(&group, 1), [86, 37, 154, 192]);
    assert_eq!(pixel_at(&group, 2), blue);

    let gray = [80, 80, 80, 255];
    let mut destination = bytes(&[gray, gray, gray]);
    assert_eq!(
        composite_row_mode_clipped(&mut destination, 0, &group, 128, BlendMode::Multiply).unwrap(),
        3
    );
    assert_eq!(pixel_at(&destination, 0), [77, 62, 61, 255]);
    assert_eq!(pixel_at(&destination, 1), [60, 54, 68, 255]);
    assert_eq!(pixel_at(&destination, 2), [61, 63, 77, 255]);
}

#[test]
fn zero_opacity_multiply_keeps_scalar_transparent_boundary_semantics() {
    let transparent_dst = [9, 8, 7, 0];
    let opaque_dst = [9, 8, 7, 255];
    let mut destination = bytes(&[transparent_dst, opaque_dst]);
    let source = bytes(&[[200, 100, 50, 200], [200, 100, 50, 200]]);

    assert_eq!(
        composite_row_mode_clipped(&mut destination, 0, &source, 0, BlendMode::Multiply).unwrap(),
        2
    );
    assert_eq!(pixel_at(&destination, 0), [0, 0, 0, 0]);
    assert_eq!(pixel_at(&destination, 1), opaque_dst);
}

#[test]
fn mode_row_validation_still_rejects_malformed_lengths_before_writing() {
    let original = bytes(&[[1, 2, 3, 255]]);
    let mut destination = original.clone();
    let err = composite_row_mode_clipped(&mut destination, 0, &[1, 2, 3], 255, BlendMode::Multiply)
        .expect_err("malformed source row must fail");
    assert!(
        err.contains("source row byte length"),
        "unexpected error: {err}"
    );
    assert_eq!(destination, original);
}
