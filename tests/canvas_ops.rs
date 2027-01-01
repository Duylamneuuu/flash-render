use flash_render::canvas::{Frame, BYTES_PER_PIXEL};
use flash_render::geometry::Rect;

fn patterned_frame(width: u32, height: u32, salt: u8) -> Frame {
    let mut frame = Frame::new(width, height).unwrap();
    for y in 0..height {
        for x in 0..width {
            frame.pixel_mut(x, y).unwrap().copy_from_slice(&[
                x as u8 + salt,
                y as u8 + 20,
                (x + y) as u8 + 40,
                255,
            ]);
        }
    }
    frame
}

fn slow_blit(
    destination: &Frame,
    source: &Frame,
    crop: Rect,
    dst_x: i32,
    dst_y: i32,
) -> (Vec<u8>, usize) {
    let mut bytes = destination.bytes().to_vec();
    let mut copied = 0;
    for source_y in i64::from(crop.y)..crop.end_y() {
        for source_x in i64::from(crop.x)..crop.end_x() {
            if source_x < 0
                || source_y < 0
                || source_x >= i64::from(source.width())
                || source_y >= i64::from(source.height())
            {
                continue;
            }
            let out_x = i64::from(dst_x) + (source_x - i64::from(crop.x));
            let out_y = i64::from(dst_y) + (source_y - i64::from(crop.y));
            if out_x < 0
                || out_y < 0
                || out_x >= i64::from(destination.width())
                || out_y >= i64::from(destination.height())
            {
                continue;
            }
            let source_index =
                (source_y as usize * source.width() as usize + source_x as usize) * BYTES_PER_PIXEL;
            let dest_index =
                (out_y as usize * destination.width() as usize + out_x as usize) * BYTES_PER_PIXEL;
            bytes[dest_index..dest_index + BYTES_PER_PIXEL]
                .copy_from_slice(&source.bytes()[source_index..source_index + BYTES_PER_PIXEL]);
            copied += 1;
        }
    }
    (bytes, copied)
}

#[test]
fn clipped_row_fill_covers_edges_and_extreme_span_inputs() {
    let mut frame = patterned_frame(4, 3, 0);
    let color = [200, 100, 50, 128];
    assert_eq!(frame.fill_row_clipped(1, -2, 3, color), 3);
    for x in 0..3 {
        assert_eq!(frame.pixel(x, 1).unwrap(), &color[..]);
    }
    assert_eq!(frame.pixel(3, 1).unwrap(), &[3, 21, 44, 255][..]);

    assert_eq!(frame.fill_row_clipped(0, 0, 4, color), 4);
    assert_eq!(frame.fill_row_clipped(0, 4, 5, color), 0);
    assert_eq!(frame.fill_row_clipped(0, 2, 2, color), 0);
    assert_eq!(frame.fill_row_clipped(0, 3, 1, color), 0);
    assert_eq!(frame.fill_row_clipped(-1, 0, 4, color), 0);
    assert_eq!(frame.fill_row_clipped(3, 0, 4, color), 0);
    assert_eq!(frame.fill_row_clipped(2, i64::MIN, i64::MAX, color), 4);
}

#[test]
fn clipped_rect_fill_covers_negative_extreme_empty_and_offscreen_edges() {
    let mut frame = Frame::new(4, 3).unwrap();
    let color = [9, 8, 7, 255];
    let partial = Rect {
        x: -1,
        y: -1,
        width: 3,
        height: 3,
    };
    assert_eq!(frame.fill_rect_clipped(partial, color), 4);
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(frame.pixel(x, y).unwrap(), &color[..]);
        }
    }
    assert_eq!(frame.pixel(2, 0).unwrap(), &[0, 0, 0, 0][..]);

    let huge = Rect {
        x: -10,
        y: 0,
        width: u32::MAX,
        height: 3,
    };
    assert_eq!(frame.fill_rect_clipped(huge, color), 12);
    for empty in [
        Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 2,
        },
        Rect {
            x: 0,
            y: 0,
            width: 2,
            height: 0,
        },
        Rect {
            x: 10,
            y: 0,
            width: 2,
            height: 2,
        },
    ] {
        assert_eq!(frame.fill_rect_clipped(empty, [1, 1, 1, 1]), 0);
    }
}

#[test]
fn crop_blit_matches_slow_reference_at_every_edge() {
    let source = patterned_frame(5, 4, 3);
    let full = Rect {
        x: 0,
        y: 0,
        width: 5,
        height: 4,
    };
    let cases = [
        (full, 0, 0, "unaligned exact copy"),
        (full, -1, 0, "destination left edge"),
        (full, 2, 0, "destination right edge"),
        (full, 0, -1, "destination top edge"),
        (full, 0, 2, "destination bottom edge"),
        (
            Rect {
                x: -1,
                y: -1,
                width: 4,
                height: 4,
            },
            0,
            0,
            "source left and top crop edges",
        ),
        (
            Rect {
                x: 3,
                y: 2,
                width: 5,
                height: 5,
            },
            0,
            0,
            "source right and bottom crop edges",
        ),
        (full, -10, 0, "fully offscreen destination left"),
        (full, 10, 0, "fully offscreen destination right"),
        (
            Rect {
                x: 100,
                y: 0,
                width: 2,
                height: 2,
            },
            0,
            0,
            "fully offscreen source crop",
        ),
        (
            Rect {
                x: 1,
                y: 1,
                width: 0,
                height: 2,
            },
            0,
            0,
            "empty crop",
        ),
    ];

    for (crop, dst_x, dst_y, label) in cases {
        let mut actual = patterned_frame(4, 3, 90);
        let expected_source = patterned_frame(4, 3, 90);
        let (expected, expected_count) = slow_blit(&expected_source, &source, crop, dst_x, dst_y);
        let count = actual.blit_crop(&source, crop, dst_x, dst_y);
        assert_eq!(count, expected_count, "count mismatch for {label}");
        assert_eq!(actual.bytes(), &expected[..], "pixels mismatch for {label}");
    }
}

#[test]
fn crop_blit_preserves_alignment_when_destination_is_negative() {
    let mut source = Frame::new(3, 1).unwrap();
    source.bytes_mut().copy_from_slice(&[
        1, 0, 0, 255, // x0
        2, 0, 0, 255, // x1
        3, 0, 0, 255, // x2
    ]);
    let mut destination = Frame::new(2, 1).unwrap();
    let copied = destination.blit_crop(
        &source,
        Rect {
            x: 0,
            y: 0,
            width: 3,
            height: 1,
        },
        -1,
        0,
    );
    assert_eq!(copied, 2);
    assert_eq!(destination.pixel(0, 0).unwrap(), &[2, 0, 0, 255][..]);
    assert_eq!(destination.pixel(1, 0).unwrap(), &[3, 0, 0, 255][..]);
}
