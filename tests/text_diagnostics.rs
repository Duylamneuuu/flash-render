use flash_render::text::{
    diagnose_text, layout_text, layout_text_detailed, TextAlignment, TextLayoutError,
    TextOverflowCause,
};

#[test]
fn realistic_utf8_input_reports_missing_characters_with_node_id() {
    let report = diagnose_text("caption-vn", "Xin chào\n☀️ éé", None, TextAlignment::Left).unwrap();

    let characters = report
        .unsupported_glyphs
        .iter()
        .map(|entry| entry.character)
        .collect::<Vec<_>>();
    assert_eq!(characters, vec!['à', '☀', '\u{fe0f}', 'é']);
    assert!(report
        .unsupported_glyphs
        .iter()
        .all(|entry| entry.node_id == "caption-vn"));

    let a_acute = report
        .unsupported_glyphs
        .iter()
        .find(|entry| entry.character == 'à')
        .unwrap();
    assert_eq!((a_acute.first_line, a_acute.first_column), (0, 6));
    assert_eq!(a_acute.occurrences, 1);

    let sun = report
        .unsupported_glyphs
        .iter()
        .find(|entry| entry.character == '☀')
        .unwrap();
    assert_eq!((sun.first_line, sun.first_column), (1, 0));
    assert_eq!(sun.occurrences, 1);

    let variation = report
        .unsupported_glyphs
        .iter()
        .find(|entry| entry.character == '\u{fe0f}')
        .unwrap();
    assert_eq!((variation.first_line, variation.first_column), (1, 1));

    let e_acute = report
        .unsupported_glyphs
        .iter()
        .find(|entry| entry.character == 'é')
        .unwrap();
    assert_eq!((e_acute.first_line, e_acute.first_column), (1, 3));
    assert_eq!(e_acute.occurrences, 2);
    assert!(report.overflow.is_none());
}

#[test]
fn crlf_carriage_return_is_not_reported_but_control_scalars_are() {
    let crlf = diagnose_text("caption", "A\r\nB", None, TextAlignment::Left).unwrap();
    assert!(crlf.unsupported_glyphs.is_empty());

    let control = diagnose_text("caption", "A\tB", None, TextAlignment::Left).unwrap();
    assert_eq!(control.unsupported_glyphs.len(), 1);
    assert_eq!(control.unsupported_glyphs[0].character, '\t');
    assert_eq!(
        (
            control.unsupported_glyphs[0].first_line,
            control.unsupported_glyphs[0].first_column
        ),
        (0, 1)
    );
}

#[test]
fn overflow_reports_node_id_and_exact_glyph_location() {
    let report = diagnose_text("caption", "i\nABC", Some(5), TextAlignment::Left).unwrap();
    let overflow = report.overflow.expect("narrow glyph must overflow");

    assert_eq!(overflow.node_id, "caption");
    assert_eq!(overflow.cause, TextOverflowCause::GlyphTooWide);
    assert_eq!(overflow.hard_line, Some(1));
    assert_eq!(overflow.scalar_index, Some(0));
    assert_eq!(overflow.width, 5);
    assert_eq!(overflow.advance, Some(6));
    assert!(report.unsupported_glyphs.is_empty());
}

#[test]
fn leading_space_overflow_is_reported_but_dropped_separator_is_not() {
    let leading = diagnose_text("caption", " i", Some(3), TextAlignment::Left).unwrap();
    let overflow = leading
        .overflow
        .expect("leading narrow space must overflow");
    assert_eq!(overflow.cause, TextOverflowCause::GlyphTooWide);
    assert_eq!(overflow.scalar_index, Some(0));
    assert_eq!(overflow.advance, Some(4));

    let separator = diagnose_text("caption", "i i", Some(3), TextAlignment::Left).unwrap();
    assert!(separator.overflow.is_none());
}

#[test]
fn zero_width_is_structured_overflow_even_for_empty_text() {
    let report = diagnose_text("caption", "", Some(0), TextAlignment::Left).unwrap();
    let overflow = report.overflow.expect("zero width must overflow");

    assert_eq!(overflow.cause, TextOverflowCause::ZeroWidth);
    assert_eq!(overflow.width, 0);
    assert_eq!(overflow.hard_line, None);
    assert_eq!(overflow.scalar_index, None);
    assert_eq!(overflow.advance, None);
}

#[test]
fn detailed_layout_error_matches_legacy_string_error() {
    let detailed = layout_text_detailed("AB", Some(5), TextAlignment::Left).unwrap_err();
    assert_eq!(
        detailed,
        TextLayoutError::GlyphTooWide {
            hard_line: 0,
            scalar_index: 0,
            width: 5,
            advance: 6,
        }
    );
    assert_eq!(
        layout_text("AB", Some(5), TextAlignment::Left).unwrap_err(),
        "wrap width 5 is narrower than one glyph advance 6"
    );
}

#[test]
fn empty_node_id_is_rejected_before_diagnostics() {
    assert!(diagnose_text("", "é", None, TextAlignment::Left).is_err());
}
