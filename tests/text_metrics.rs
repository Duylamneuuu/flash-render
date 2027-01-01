use flash_render::text::{
    glyph_metrics, measure_line, measure_text, GLYPH_HEIGHT, LINE_ADVANCE, MAX_GLYPH_WIDTH,
};

#[test]
fn printable_ascii_have_deterministic_bounded_advances() {
    for value in ' '..='~' {
        let metrics = glyph_metrics(value);
        assert!(metrics.advance > 0, "{value} must advance");
        assert!(u32::from(metrics.width) <= MAX_GLYPH_WIDTH);
        assert!(!metrics.replacement, "{value} is supported ASCII");
    }

    assert_eq!(glyph_metrics('H').advance, 6);
    assert_eq!(glyph_metrics('i').advance, 2);
    assert_eq!(measure_line("Hi").advance_width, 8);
    assert_eq!(measure_line("line").advance_width, 16);
}

#[test]
fn unsupported_scalars_use_question_mark_replacement_metrics() {
    let replacement = glyph_metrics('?');
    for value in ['é', '\u{7}', '🙂', '\t'] {
        let metrics = glyph_metrics(value);
        assert_eq!(metrics.width, replacement.width);
        assert_eq!(metrics.advance, replacement.advance);
        assert!(metrics.replacement);
    }

    let line = measure_line("Aé🙂");
    assert_eq!(line.scalar_count, 3);
    assert_eq!(line.replacement_count, 2);
    assert_eq!(line.advance_width, 18);
}

#[test]
fn hard_line_breaks_include_empty_and_trailing_lines() {
    let metrics = measure_text("ab\n\ncd\n");
    assert_eq!(metrics.line_count, 4);
    assert_eq!(measure_line("ab").advance_width, 12);
    assert_eq!(measure_line("cd").advance_width, 12);
    assert_eq!(metrics.max_advance_width, 12);
    assert_eq!(metrics.height, GLYPH_HEIGHT + 3 * LINE_ADVANCE);
}

#[test]
fn crlf_and_lf_measure_identically() {
    assert_eq!(measure_text("a\r\nb"), measure_text("a\nb"));
    assert_eq!(measure_line("abc\r"), measure_line("abc"));
}

#[test]
fn empty_text_is_one_empty_line_boundary_case() {
    let metrics = measure_text("");
    assert_eq!(metrics.line_count, 1);
    assert_eq!(metrics.max_advance_width, 0);
    assert_eq!(metrics.height, GLYPH_HEIGHT);
    assert_eq!(measure_line("").scalar_count, 0);
}
