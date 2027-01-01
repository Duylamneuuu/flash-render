use flash_render::canvas::{Frame, BYTES_PER_PIXEL, MAX_AXIS, MAX_PIXELS};

#[test]
fn rejects_invalid_dimensions_before_allocation() {
    for (width, height, field) in [
        (0, 1, "width"),
        (1, 0, "height"),
        (MAX_AXIS + 1, 1, "width"),
        (1, MAX_AXIS + 1, "height"),
        (4096, 4097, "pixels"),
    ] {
        let err = Frame::new(width, height).expect_err("invalid dimensions must fail");
        assert!(
            err.contains(field),
            "error for {width}x{height} should name {field}: {err}"
        );
    }
}

#[test]
fn accepts_exact_pixel_bound_with_row_major_layout() {
    let frame = Frame::new(4096, 4096).expect("exact maximum pixel count should fit");
    assert_eq!(
        u64::from(frame.width()) * u64::from(frame.height()),
        MAX_PIXELS
    );
    assert_eq!(frame.bytes().len(), MAX_PIXELS as usize * BYTES_PER_PIXEL);
    assert!(frame.bytes().iter().all(|byte| *byte == 0));
}

#[test]
fn writes_first_and_last_pixels_through_views() {
    let mut frame = Frame::new(3, 2).unwrap();
    frame
        .pixel_mut(0, 0)
        .unwrap()
        .copy_from_slice(&[1, 2, 3, 4]);
    frame
        .pixel_mut(2, 1)
        .unwrap()
        .copy_from_slice(&[250, 251, 252, 255]);

    assert_eq!(frame.pixel(0, 0), Some(&[1, 2, 3, 4][..]));
    assert_eq!(frame.pixel(2, 1), Some(&[250, 251, 252, 255][..]));
    assert_eq!(&frame.bytes()[..4], &[1, 2, 3, 4]);
    assert_eq!(&frame.bytes()[20..24], &[250, 251, 252, 255]);
}

#[test]
fn rejects_out_of_bounds_pixel_views_without_panicking() {
    let mut frame = Frame::new(2, 2).unwrap();
    assert!(frame.pixel(2, 0).is_none());
    assert!(frame.pixel(0, 2).is_none());
    assert!(frame.pixel_mut(2, 0).is_none());
    assert!(frame.pixel_mut(0, 2).is_none());
}

#[test]
fn mutable_bytes_use_tightly_packed_row_major_order() {
    let mut frame = Frame::new(2, 2).unwrap();
    frame.bytes_mut().copy_from_slice(&[
        10, 0, 0, 255, // (0,0)
        20, 0, 0, 255, // (1,0)
        30, 0, 0, 255, // (0,1)
        40, 0, 0, 255, // (1,1)
    ]);
    assert_eq!(frame.pixel(0, 0).unwrap()[0], 10);
    assert_eq!(frame.pixel(1, 0).unwrap()[0], 20);
    assert_eq!(frame.pixel(0, 1).unwrap()[0], 30);
    assert_eq!(frame.pixel(1, 1).unwrap()[0], 40);
}
