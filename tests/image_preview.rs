use flash_render::canvas::MAX_AXIS;
use flash_render::image::downsample_preview_rgba;

fn rgba_pixels(pixels: &[[u8; 4]]) -> Vec<u8> {
    pixels.iter().flatten().copied().collect()
}

#[test]
fn dimensions_are_aspect_preserving_bounded_and_never_upscale() {
    let wide = vec![0; 4 * 2 * 4];
    let preview = downsample_preview_rgba(&wide, 4, 2, 2, 2).unwrap();
    assert_eq!((preview.width(), preview.height()), (2, 1));
    assert_eq!(preview.pixels().len(), 8);

    let tall = vec![0; 2 * 4 * 4];
    let preview = downsample_preview_rgba(&tall, 2, 4, 2, 2).unwrap();
    assert_eq!((preview.width(), preview.height()), (1, 2));
    assert_eq!(preview.pixels().len(), 8);

    let small = rgba_pixels(&[
        [1, 2, 3, 4],
        [5, 6, 7, 8],
        [9, 10, 11, 12],
        [13, 14, 15, 16],
    ]);
    let preview = downsample_preview_rgba(&small, 2, 2, 4, 4).unwrap();
    assert_eq!((preview.width(), preview.height()), (2, 2));
    assert_eq!(preview.pixels(), small.as_slice());
}

#[test]
fn no_resize_direct_copy_preserves_transparent_color_channels() {
    let source = rgba_pixels(&[[123, 5, 9, 0]]);
    let preview = downsample_preview_rgba(&source, 1, 1, 1, 1).unwrap();
    assert_eq!((preview.width(), preview.height()), (1, 1));
    assert_eq!(preview.pixels(), source.as_slice());
}

#[test]
fn filtered_alpha_rounding_to_zero_returns_transparent_black() {
    let source = rgba_pixels(&[[255, 0, 0, 1], [0, 0, 0, 0], [0, 0, 0, 0]]);
    let preview = downsample_preview_rgba(&source, 3, 1, 1, 1).unwrap();
    assert_eq!((preview.width(), preview.height()), (1, 1));
    assert_eq!(preview.pixels(), &[0, 0, 0, 0]);
}

#[test]
fn fractional_area_filtering_uses_partial_edge_coverage() {
    let source = rgba_pixels(&[[0, 0, 0, 255], [128, 128, 128, 255], [255, 255, 255, 255]]);
    let preview = downsample_preview_rgba(&source, 3, 1, 2, 1).unwrap();
    assert_eq!((preview.width(), preview.height()), (2, 1));
    assert_eq!(
        preview.pixels(),
        rgba_pixels(&[[43, 43, 43, 255], [213, 213, 213, 255]]).as_slice()
    );
}

#[test]
fn checkerboard_downsamples_to_exact_midgray() {
    let mut source = Vec::new();
    for y in 0..4 {
        for x in 0..4 {
            let value = if (x + y) % 2 == 0 { 0 } else { 255 };
            source.extend_from_slice(&[value, value, value, 255]);
        }
    }
    let preview = downsample_preview_rgba(&source, 4, 4, 2, 2).unwrap();
    assert_eq!((preview.width(), preview.height()), (2, 2));
    let expected = rgba_pixels(&[[128, 128, 128, 255]; 4]);
    assert_eq!(preview.pixels(), expected.as_slice());
}

#[test]
fn premultiplied_alpha_prevents_transparent_edge_color_bleed() {
    let source = rgba_pixels(&[
        [255, 0, 0, 255],
        [0, 255, 0, 0],
        [255, 0, 0, 255],
        [0, 255, 0, 0],
    ]);
    let preview = downsample_preview_rgba(&source, 2, 2, 1, 1).unwrap();
    assert_eq!(preview.pixels(), &[255, 0, 0, 128]);

    let transparent = rgba_pixels(&[[0, 255, 0, 0], [255, 0, 0, 0]]);
    let preview = downsample_preview_rgba(&transparent, 2, 1, 1, 1).unwrap();
    assert_eq!(preview.pixels(), &[0, 0, 0, 0]);
}

#[test]
fn invalid_dimensions_and_byte_lengths_fail_before_allocation() {
    let source = vec![0; 4];
    for (width, height, field) in [
        (0, 1, "source width"),
        (1, 0, "source height"),
        (MAX_AXIS + 1, 1, "source width"),
        (1, MAX_AXIS + 1, "source height"),
    ] {
        let err = downsample_preview_rgba(&source, width, height, 1, 1)
            .expect_err("invalid source dimensions must fail");
        assert!(err.contains(field), "unexpected error: {err}");
    }

    for (max_width, max_height, field) in [
        (0, 1, "preview bound width"),
        (1, 0, "preview bound height"),
        (MAX_AXIS + 1, 1, "preview bound width"),
        (4096, 4097, "preview bound pixels"),
    ] {
        let err = downsample_preview_rgba(&source, 1, 1, max_width, max_height)
            .expect_err("invalid preview bounds must fail");
        assert!(err.contains(field), "unexpected error: {err}");
    }

    for bytes in [vec![0; 3], vec![0; 5]] {
        let err = downsample_preview_rgba(&bytes, 1, 1, 1, 1)
            .expect_err("incorrect byte length must fail");
        assert!(
            err.contains("source byte length"),
            "unexpected error: {err}"
        );
    }
}
