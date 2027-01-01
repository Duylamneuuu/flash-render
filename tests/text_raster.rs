use flash_render::canvas::Frame;
use flash_render::text::{glyph_bitmap, glyph_metrics, rasterize_text, MAX_GLYPH_WIDTH};

const WHITE: [u8; 4] = [255, 255, 255, 255];

fn pattern(frame: &Frame) -> Vec<String> {
    (0..frame.height())
        .map(|y| {
            (0..frame.width())
                .map(|x| {
                    if frame.pixel(x, y).expect("test coordinate")[3] == 0 {
                        '.'
                    } else {
                        '#'
                    }
                })
                .collect()
        })
        .collect()
}

#[test]
fn printable_ascii_bitmaps_stay_within_declared_metrics() {
    for value in ' '..='~' {
        let metrics = glyph_metrics(value);
        let unused_right_bits = MAX_GLYPH_WIDTH - u32::from(metrics.width);
        let allowed_mask = if metrics.width == 0 {
            0
        } else {
            (((1u16 << metrics.width) - 1) as u8) << unused_right_bits
        };
        for row in glyph_bitmap(value) {
            assert_eq!(
                row & !allowed_mask,
                0,
                "{value} bitmap uses ink outside its declared width"
            );
        }
    }
}

#[test]
fn two_lines_match_independent_golden_bitmap_positions() {
    let mut frame = Frame::new(12, 16).expect("small frame");
    let rasterized = rasterize_text(&mut frame, 0, 0, "Hi\nA?", WHITE);

    assert_eq!(rasterized.line_count, 2);
    assert_eq!(rasterized.replacement_count, 0);
    assert_eq!(
        pattern(&frame),
        vec![
            "#...#.#.....",
            "#...#.......",
            "#...#.#.....",
            "#####.#.....",
            "#...#.#.....",
            "#...#.#.....",
            "#...#.#.....",
            "............",
            "............",
            ".###...###..",
            "#...#.#...#.",
            "#...#.....#.",
            "#####....#..",
            "#...#...#...",
            "#...#.......",
            "#...#...#...",
        ]
    );
}

#[test]
fn unsupported_scalars_render_question_mark_golden() {
    let mut frame = Frame::new(11, 7).expect("small frame");
    let rasterized = rasterize_text(&mut frame, 0, 0, "é🙂", WHITE);

    assert_eq!(rasterized.replacement_count, 2);
    assert_eq!(glyph_bitmap('é'), glyph_bitmap('?'));
    assert_eq!(
        pattern(&frame),
        vec![
            ".###...###.",
            "#...#.#...#",
            "....#.....#",
            "...#.....#.",
            "..#.....#..",
            "...........",
            "..#.....#..",
        ]
    );
}

#[test]
fn tiny_canvas_clips_negative_and_positive_edges() {
    let mut top_left = Frame::new(4, 4).expect("tiny frame");
    let clipped = rasterize_text(&mut top_left, -1, -1, "H", WHITE);
    assert_eq!(clipped.pixels_written, 7);
    assert_eq!(pattern(&top_left), vec!["...#", "...#", "####", "...#"]);

    let mut bottom_right = Frame::new(4, 4).expect("tiny frame");
    let clipped = rasterize_text(&mut bottom_right, 1, 2, "H", WHITE);
    assert_eq!(clipped.pixels_written, 2);
    assert_eq!(pattern(&bottom_right), vec!["....", "....", ".#..", ".#.."]);
}

#[test]
fn empty_and_fully_offscreen_text_are_bounded_noops() {
    let mut frame = Frame::new(3, 2).expect("tiny frame");
    let empty = rasterize_text(&mut frame, 0, 0, "", WHITE);
    assert_eq!(empty.line_count, 1);
    assert_eq!(empty.pixels_written, 0);

    let offscreen = rasterize_text(&mut frame, -100, 100, "hello", WHITE);
    assert_eq!(offscreen.pixels_written, 0);
    assert!(frame.bytes().iter().all(|byte| *byte == 0));
}

#[test]
fn confusable_ascii_pairs_have_distinct_bitmaps() {
    assert_ne!(glyph_bitmap('('), glyph_bitmap('{'));
    assert_ne!(glyph_bitmap(')'), glyph_bitmap('}'));
    assert_ne!(glyph_bitmap('l'), glyph_bitmap('|'));
}
