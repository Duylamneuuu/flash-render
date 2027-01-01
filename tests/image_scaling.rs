use flash_render::canvas::MAX_AXIS;
use flash_render::image::{aspect_fit, scale_nearest_rgba, Fit};

const R: [u8; 4] = [255, 0, 0, 255];
const G: [u8; 4] = [0, 255, 0, 255];
const B: [u8; 4] = [0, 0, 255, 255];
const W: [u8; 4] = [255, 255, 255, 255];

fn pixels(pattern: &[[u8; 4]]) -> Vec<u8> {
    pattern.iter().flatten().copied().collect()
}

#[test]
fn nearest_neighbor_preserves_two_by_two_corner_pattern() {
    let source = pixels(&[R, G, B, W]);
    let scaled = scale_nearest_rgba(&source, 2, 2, 4, 4).unwrap();
    let expected = pixels(&[
        R, R, G, G, //
        R, R, G, G, //
        B, B, W, W, //
        B, B, W, W,
    ]);
    assert_eq!(scaled, expected);
}

#[test]
fn nearest_neighbor_downscale_samples_destination_pixel_centers() {
    let mut source = Vec::new();
    for y in 0..4u8 {
        for x in 0..4u8 {
            source.extend_from_slice(&[x, y, 0, 255]);
        }
    }
    let scaled = scale_nearest_rgba(&source, 4, 4, 2, 2).unwrap();
    assert_eq!(
        scaled,
        pixels(&[
            [1, 1, 0, 255],
            [3, 1, 0, 255],
            [1, 3, 0, 255],
            [3, 3, 0, 255],
        ])
    );
}

#[test]
fn aspect_fit_centers_square_source_in_non_square_target() {
    assert_eq!(
        aspect_fit(2, 2, 7, 5).unwrap(),
        Fit {
            x: 1,
            y: 0,
            width: 5,
            height: 5
        }
    );
}

#[test]
fn aspect_fit_handles_wide_and_tall_sources() {
    assert_eq!(
        aspect_fit(4, 2, 6, 5).unwrap(),
        Fit {
            x: 0,
            y: 1,
            width: 6,
            height: 3
        }
    );
    assert_eq!(
        aspect_fit(2, 4, 5, 6).unwrap(),
        Fit {
            x: 1,
            y: 0,
            width: 3,
            height: 6
        }
    );
    assert_eq!(
        aspect_fit(4, 2, 6, 3).unwrap(),
        Fit {
            x: 0,
            y: 0,
            width: 6,
            height: 3
        }
    );
}

#[test]
fn rejects_zero_and_excessive_dimensions_before_allocation() {
    let source = pixels(&[R]);
    for (width, height, field) in [
        (0, 1, "width"),
        (1, 0, "height"),
        (MAX_AXIS + 1, 1, "width"),
        (1, MAX_AXIS + 1, "height"),
        (4096, 4097, "pixels"),
    ] {
        let err = scale_nearest_rgba(&source, 1, 1, width, height)
            .expect_err("invalid output dimensions must fail");
        assert!(
            err.contains("output") && err.contains(field),
            "unexpected error: {err}"
        );
    }
    assert!(aspect_fit(0, 1, 10, 10)
        .expect_err("zero source width must fail")
        .contains("source width"));
    assert!(aspect_fit(1, 1, 10, 0)
        .expect_err("zero target height must fail")
        .contains("target height"));
}

#[test]
fn rejects_incorrect_source_byte_length_without_panicking() {
    let err = scale_nearest_rgba(&[255, 0, 0], 1, 1, 1, 1).expect_err("truncated source must fail");
    assert!(
        err.contains("source byte length"),
        "unexpected error: {err}"
    );
    let err = scale_nearest_rgba(&[255, 0, 0, 255, 0], 1, 1, 1, 1)
        .expect_err("overlong source must fail");
    assert!(
        err.contains("source byte length"),
        "unexpected error: {err}"
    );
}
