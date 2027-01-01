use flash_render::blend::over;
use flash_render::canvas::{Frame, ScratchBuffer, BYTES_PER_PIXEL};

fn patterned_frame(width: u32, height: u32, salt: u8) -> Frame {
    let mut frame = Frame::new(width, height).unwrap();
    for y in 0..height {
        for x in 0..width {
            frame.pixel_mut(x, y).unwrap().copy_from_slice(&[
                (x as u8).wrapping_add(salt),
                (y as u8).wrapping_add(31),
                (x + y) as u8,
                128 + ((x + y) % 2) as u8 * 127,
            ]);
        }
    }
    frame
}

fn scaled_alpha(alpha: u8, opacity: u8) -> u8 {
    ((u16::from(alpha) * u16::from(opacity) + 127) / 255) as u8
}

fn slow_composite(
    destination: &Frame,
    source: &Frame,
    dst_x: i32,
    dst_y: i32,
    opacity: u8,
) -> (Vec<u8>, usize) {
    let mut bytes = destination.bytes().to_vec();
    let mut composited = 0;
    for source_y in 0..source.height() {
        for source_x in 0..source.width() {
            let out_x = i64::from(dst_x) + i64::from(source_x);
            let out_y = i64::from(dst_y) + i64::from(source_y);
            if out_x < 0
                || out_y < 0
                || out_x >= i64::from(destination.width())
                || out_y >= i64::from(destination.height())
            {
                continue;
            }
            let mut src = [0; 4];
            src.copy_from_slice(source.pixel(source_x, source_y).unwrap());
            src[3] = scaled_alpha(src[3], opacity);
            let mut dst = [0; 4];
            dst.copy_from_slice(destination.pixel(out_x as u32, out_y as u32).unwrap());
            let out = over(src, dst);
            let index =
                (out_y as usize * destination.width() as usize + out_x as usize) * BYTES_PER_PIXEL;
            bytes[index..index + BYTES_PER_PIXEL].copy_from_slice(&out);
            composited += 1;
        }
    }
    (bytes, composited)
}

#[test]
fn clipped_subview_matches_scalar_source_over_reference() {
    let source = patterned_frame(3, 2, 10);
    let destination = patterned_frame(4, 3, 90);
    let (expected, expected_count) = slow_composite(&destination, &source, -1, 1, 128);
    let mut actual = destination.clone();

    assert_eq!(
        actual.composite_subview(&source, -1, 1, 128),
        expected_count
    );
    assert_eq!(expected_count, 4);
    assert_eq!(actual.bytes(), &expected[..]);
}

#[test]
fn full_opacity_and_partial_positive_clip_match_reference() {
    let source = patterned_frame(3, 3, 30);
    let destination = patterned_frame(3, 3, 120);
    let (expected, expected_count) = slow_composite(&destination, &source, 2, 2, 255);
    let mut actual = destination.clone();

    assert_eq!(actual.composite_subview(&source, 2, 2, 255), expected_count);
    assert_eq!(expected_count, 1);
    assert_eq!(actual.bytes(), &expected[..]);
}

#[test]
fn fully_offscreen_extreme_subviews_are_bounded_noops() {
    let source = patterned_frame(2, 2, 1);
    let original = patterned_frame(2, 2, 80);
    for (x, y) in [
        (i32::MIN, 0),
        (i32::MAX, 0),
        (0, i32::MIN),
        (0, i32::MAX),
        (-10, -10),
        (10, 10),
    ] {
        let mut destination = original.clone();
        assert_eq!(
            destination.composite_subview(&source, x, y, 255),
            0,
            "offset {x},{y}"
        );
        assert_eq!(destination.bytes(), original.bytes(), "offset {x},{y}");
    }
}

#[test]
fn scratch_reuse_zeroes_previous_frame_pixels_before_composition() {
    let red = [200, 0, 0, 255];
    let green = [0, 200, 0, 255];
    let mut scratch = ScratchBuffer::new();
    scratch
        .prepare(2, 1)
        .unwrap()
        .bytes_mut()
        .copy_from_slice(&[
            red[0], red[1], red[2], red[3], red[0], red[1], red[2], red[3],
        ]);
    let first_ptr = scratch.frame().unwrap().bytes().as_ptr();

    let second_ptr = {
        let frame = scratch.prepare(2, 1).unwrap();
        assert!(frame.bytes().iter().all(|byte| *byte == 0));
        frame.bytes().as_ptr()
    };
    assert_eq!(
        first_ptr, second_ptr,
        "same-size scratch allocation was not reused"
    );

    scratch
        .prepare(2, 1)
        .unwrap()
        .pixel_mut(0, 0)
        .unwrap()
        .copy_from_slice(&green);
    let mut destination = Frame::new(2, 1).unwrap();
    assert_eq!(
        destination.composite_subview(scratch.frame().unwrap(), 0, 0, 255),
        2
    );
    assert_eq!(destination.pixel(0, 0).unwrap(), &green[..]);
    assert_eq!(
        destination.pixel(1, 0).unwrap(),
        &[0, 0, 0, 0][..],
        "previous-frame red pixel leaked through reused scratch"
    );
}

#[test]
fn scratch_dimension_change_replaces_content_and_invalid_prepare_preserves_existing_frame() {
    let mut scratch = ScratchBuffer::new();
    scratch.prepare(2, 2).unwrap().bytes_mut().fill(77);
    scratch.prepare(1, 1).unwrap();
    assert_eq!(scratch.frame().unwrap().width(), 1);
    assert_eq!(scratch.frame().unwrap().height(), 1);
    assert!(scratch
        .frame()
        .unwrap()
        .bytes()
        .iter()
        .all(|byte| *byte == 0));

    scratch.frame().unwrap();
    scratch
        .prepare(1, 1)
        .unwrap()
        .bytes_mut()
        .copy_from_slice(&[1, 2, 3, 4]);
    let before = scratch.frame().unwrap().bytes().to_vec();
    let err = scratch.prepare(0, 1).expect_err("zero width must fail");
    assert!(err.contains("width"), "unexpected error: {err}");
    assert_eq!(scratch.frame().unwrap().bytes(), &before[..]);
}
