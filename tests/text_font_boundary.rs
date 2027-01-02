use flash_render::canvas::Frame;
use flash_render::text::{
    diagnose_text, glyph_bitmap, glyph_metrics, measure_text, rasterize_text, TextAlignment,
    MAX_GLYPH_WIDTH,
};

const ASCII_SAMPLE: &str = include_str!("../fixtures/text/ascii-banner.txt");
const UTF8_SAMPLE: &str = include_str!("../fixtures/text/utf8-fallback.txt");
const CRLF_SAMPLE: &str = include_str!("../fixtures/text/crlf-caption.txt");
const SUPPORT_TABLE: &str = include_str!("../fixtures/text/font-support.tsv");

#[test]
fn font_support_table_covers_exactly_printable_ascii() {
    let mut entries = Vec::new();
    for line in SUPPORT_TABLE.lines() {
        if line.starts_with('#') {
            continue;
        }
        let fields = line.split('\t').collect::<Vec<_>>();
        assert_eq!(fields.len(), 3, "malformed support row {line:?}");
        let codepoint = u32::from_str_radix(fields[0], 16).unwrap();
        let width = fields[1].parse::<u8>().unwrap();
        let advance = fields[2].parse::<u8>().unwrap();
        entries.push((codepoint, width, advance));
    }

    assert_eq!(entries.len(), 95);
    for (index, (codepoint, width, advance)) in entries.iter().copied().enumerate() {
        assert_eq!(codepoint, 0x20 + index as u32);
        let value = char::from_u32(codepoint).unwrap();
        let metrics = glyph_metrics(value);
        assert_eq!(metrics.width, width, "width for U+{codepoint:04X}");
        assert_eq!(metrics.advance, advance, "advance for U+{codepoint:04X}");
        assert!(!metrics.replacement, "U+{codepoint:04X} must be supported");
        assert!(u32::from(metrics.width) <= MAX_GLYPH_WIDTH);
    }
}

#[test]
fn every_documented_character_has_bounded_bitmap_and_nonspace_ink() {
    for value in ' '..='~' {
        let metrics = glyph_metrics(value);
        let rows = glyph_bitmap(value);
        let unused_right_bits = MAX_GLYPH_WIDTH - u32::from(metrics.width);
        let allowed_mask = if metrics.width == 0 {
            0
        } else {
            (((1u16 << metrics.width) - 1) as u8) << unused_right_bits
        };
        let mut ink = 0u8;
        for row in rows {
            assert_eq!(row & !allowed_mask, 0, "{value} ink escapes declared width");
            ink |= row;
        }
        if value == ' ' {
            assert_eq!(ink, 0);
        } else {
            assert_ne!(ink, 0, "{value} must have visible ink");
        }
    }
}

#[test]
fn ascii_caption_sample_has_no_fallback() {
    let diagnostics =
        diagnose_text("ascii-caption", ASCII_SAMPLE, None, TextAlignment::Left).unwrap();
    assert!(diagnostics.unsupported_glyphs.is_empty());
    assert!(diagnostics.overflow.is_none());

    let mut frame = Frame::new(160, 32).unwrap();
    let rasterized = rasterize_text(&mut frame, 0, 0, ASCII_SAMPLE, [255; 4]);
    assert_eq!(rasterized.replacement_count, 0);
    assert_eq!(rasterized.line_count, 2);
    assert!(rasterized.pixels_written > 0);
}

#[test]
fn utf8_caption_sample_gracefully_uses_question_mark_fallback() {
    let diagnostics =
        diagnose_text("utf8-caption", UTF8_SAMPLE, None, TextAlignment::Left).unwrap();
    assert!(!diagnostics.unsupported_glyphs.is_empty());
    assert!(diagnostics
        .unsupported_glyphs
        .iter()
        .all(|entry| entry.node_id == "utf8-caption"));

    let unsupported_count = diagnostics
        .unsupported_glyphs
        .iter()
        .map(|entry| entry.occurrences)
        .sum::<usize>();
    let expected_unsupported = UTF8_SAMPLE
        .chars()
        .filter(|value| *value != '\n' && glyph_metrics(*value).replacement)
        .count();
    assert_eq!(unsupported_count, expected_unsupported);

    for value in UTF8_SAMPLE.chars().filter(|value| *value != '\n') {
        if glyph_metrics(value).replacement {
            let replacement = glyph_metrics('?');
            assert_eq!(glyph_metrics(value).width, replacement.width);
            assert_eq!(glyph_metrics(value).advance, replacement.advance);
            assert_eq!(glyph_bitmap(value), glyph_bitmap('?'));
        }
    }

    let mut frame = Frame::new(200, 40).unwrap();
    let rasterized = rasterize_text(&mut frame, 0, 0, UTF8_SAMPLE, [255; 4]);
    assert_eq!(rasterized.replacement_count as usize, unsupported_count);
    assert!(rasterized.pixels_written > 0);
}

#[test]
fn crlf_caption_sample_matches_lf_metrics_without_carriage_return_fallback() {
    let lf_equivalent = CRLF_SAMPLE.replace("\r\n", "\n");
    assert_eq!(measure_text(CRLF_SAMPLE), measure_text(&lf_equivalent));

    let diagnostics =
        diagnose_text("crlf-caption", CRLF_SAMPLE, None, TextAlignment::Left).unwrap();
    assert!(diagnostics.unsupported_glyphs.is_empty());
}
