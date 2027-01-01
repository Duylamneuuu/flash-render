use flash_render::blend::{composite_row_clipped, over};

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
fn full_opacity_row_matches_scalar_source_over() {
    let source_pixels = [
        [200, 100, 50, 255],
        [10, 20, 30, 128],
        [250, 0, 0, 64],
        [1, 2, 3, 0],
    ];
    let destination_pixels = [
        [1, 2, 3, 4],
        [17, 91, 201, 43],
        [20, 40, 60, 128],
        [200, 210, 220, 254],
        [9, 8, 7, 0],
        [5, 6, 7, 8],
    ];
    let source = bytes(&source_pixels);
    let original = bytes(&destination_pixels);
    let mut destination = original.clone();

    assert_eq!(
        composite_row_clipped(&mut destination, 2, &source, 255).unwrap(),
        4
    );
    for x in 0..destination_pixels.len() {
        let expected = if (2..6).contains(&x) {
            over(source_pixels[x - 2], destination_pixels[x])
        } else {
            destination_pixels[x]
        };
        assert_eq!(pixel_at(&destination, x), expected, "pixel {x}");
    }
    assert_eq!(&destination[..8], &original[..8], "left boundary changed");
}

#[test]
fn negative_and_positive_offsets_clip_destination_boundaries() {
    let source_pixels = [[10, 0, 0, 255], [20, 0, 0, 255], [30, 0, 0, 255]];
    let destination_pixels = [
        [1, 1, 1, 255],
        [2, 2, 2, 255],
        [3, 3, 3, 255],
        [4, 4, 4, 255],
    ];
    let source = bytes(&source_pixels);
    let original = bytes(&destination_pixels);

    let mut negative = original.clone();
    assert_eq!(
        composite_row_clipped(&mut negative, -1, &source, 255).unwrap(),
        2
    );
    assert_eq!(pixel_at(&negative, 0), source_pixels[1]);
    assert_eq!(pixel_at(&negative, 1), source_pixels[2]);
    assert_eq!(pixel_at(&negative, 2), destination_pixels[2]);
    assert_eq!(pixel_at(&negative, 3), destination_pixels[3]);

    let mut positive = original.clone();
    assert_eq!(
        composite_row_clipped(&mut positive, 3, &source, 255).unwrap(),
        1
    );
    assert_eq!(&positive[..12], &original[..12]);
    assert_eq!(pixel_at(&positive, 3), source_pixels[0]);
}

#[test]
fn opacity_scales_source_alpha_before_scalar_composition() {
    let dst = [20, 40, 60, 128];
    let mut destination = bytes(&[dst, dst]);
    let source = bytes(&[[200, 100, 50, 255], [100, 50, 200, 100]]);

    assert_eq!(
        composite_row_clipped(&mut destination, 0, &source, 128).unwrap(),
        2
    );
    assert_eq!(pixel_at(&destination, 0), over([200, 100, 50, 128], dst));
    assert_eq!(pixel_at(&destination, 1), over([100, 50, 200, 50], dst));
}

#[test]
fn zero_opacity_still_matches_scalar_transparent_source_semantics() {
    let transparent_dst = [9, 8, 7, 0];
    let opaque_dst = [9, 8, 7, 255];
    let mut destination = bytes(&[transparent_dst, opaque_dst]);
    let source = bytes(&[[200, 100, 50, 200], [200, 100, 50, 200]]);

    assert_eq!(
        composite_row_clipped(&mut destination, 0, &source, 0).unwrap(),
        2
    );
    assert_eq!(pixel_at(&destination, 0), [0, 0, 0, 0]);
    assert_eq!(pixel_at(&destination, 1), opaque_dst);
}

#[test]
fn fully_outside_empty_and_extreme_offsets_are_noops() {
    let source = bytes(&[[1, 2, 3, 255]]);
    let original = bytes(&[[9, 9, 9, 255]]);
    for offset in [-20, i32::MIN, 20, i32::MAX] {
        let mut destination = original.clone();
        assert_eq!(
            composite_row_clipped(&mut destination, offset, &source, 255).unwrap(),
            0
        );
        assert_eq!(destination, original, "offset {offset} changed destination");
    }

    let mut destination = original.clone();
    assert_eq!(
        composite_row_clipped(&mut destination, 0, &[], 255).unwrap(),
        0
    );
    assert_eq!(composite_row_clipped(&mut [], 0, &source, 255).unwrap(), 0);
    assert_eq!(destination, original);
}

#[test]
fn malformed_row_lengths_error_before_writing() {
    let original = bytes(&[[1, 2, 3, 255]]);
    let mut bad_destination = vec![1, 2, 3, 255, 99];
    let source = bytes(&[[4, 5, 6, 255]]);
    let err = composite_row_clipped(&mut bad_destination, 0, &source, 255)
        .expect_err("destination length must fail");
    assert!(
        err.contains("destination row byte length"),
        "unexpected error: {err}"
    );

    let mut destination = original.clone();
    let err = composite_row_clipped(&mut destination, 0, &[4, 5, 6], 255)
        .expect_err("source length must fail");
    assert!(
        err.contains("source row byte length"),
        "unexpected error: {err}"
    );
    assert_eq!(destination, original);
}

#[test]
fn scalar_reference_matches_manual_half_alpha_row() {
    let dst = [20, 40, 60, 128];
    let src = [200, 100, 50, 128];
    let mut destination = bytes(&[dst]);
    assert_eq!(
        composite_row_clipped(&mut destination, 0, &bytes(&[src]), 255).unwrap(),
        1
    );
    assert_eq!(pixel_at(&destination, 0), [140, 80, 53, 192]);
}
