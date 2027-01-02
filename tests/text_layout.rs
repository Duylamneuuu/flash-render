use flash_render::text::{layout_text, TextAlignment, GLYPH_HEIGHT, LINE_ADVANCE};

fn texts(layout: &flash_render::text::TextLayout) -> Vec<&str> {
    layout.lines.iter().map(|line| line.text.as_str()).collect()
}

#[test]
fn long_words_split_at_exact_advance_width_boundaries() {
    let layout = layout_text("aaaaa", Some(12), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["aa", "aa", "a"]);
    assert_eq!(
        layout
            .lines
            .iter()
            .map(|line| line.advance_width)
            .collect::<Vec<_>>(),
        vec![12, 12, 6]
    );
    assert_eq!(layout.max_advance_width, 12);
    assert_eq!(layout.container_width, 12);
    assert_eq!(layout.height, GLYPH_HEIGHT + 2 * LINE_ADVANCE);
}

#[test]
fn greedy_word_wrap_uses_last_fitting_space_and_omits_separator() {
    let layout = layout_text("AB CD", Some(16), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["AB", "CD"]);
    assert_eq!(layout.lines[0].advance_width, 12);
    assert_eq!(layout.lines[1].advance_width, 12);

    let wide = layout_text("AB CD", Some(28), TextAlignment::Left).unwrap();
    assert_eq!(texts(&wide), vec!["AB CD"]);
    assert_eq!(wide.max_advance_width, 28);
}

#[test]
fn explicit_empty_and_trailing_newlines_are_preserved_through_wrapping() {
    let layout = layout_text("AB\n\nCD\n", Some(20), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["AB", "", "CD", ""]);
    assert_eq!(layout.lines.len(), 4);
    assert_eq!(layout.height, GLYPH_HEIGHT + 3 * LINE_ADVANCE);
}

#[test]
fn empty_text_is_one_empty_visual_line() {
    let layout = layout_text("", Some(10), TextAlignment::Right).unwrap();
    assert_eq!(texts(&layout), vec![""]);
    assert_eq!(layout.max_advance_width, 0);
    assert_eq!(layout.container_width, 10);
    assert_eq!(layout.height, GLYPH_HEIGHT);
    assert_eq!(layout.lines[0].x_offset, 10);
}

#[test]
fn center_and_right_alignment_use_container_slack() {
    let centered = layout_text("AB\nA", None, TextAlignment::Center).unwrap();
    assert_eq!(centered.container_width, 12);
    assert_eq!(
        centered
            .lines
            .iter()
            .map(|line| line.x_offset)
            .collect::<Vec<_>>(),
        vec![0, 3]
    );

    let right = layout_text("AB\nA", Some(18), TextAlignment::Right).unwrap();
    assert_eq!(right.container_width, 18);
    assert_eq!(
        right
            .lines
            .iter()
            .map(|line| line.x_offset)
            .collect::<Vec<_>>(),
        vec![6, 12]
    );
}

#[test]
fn crlf_wraps_the_same_as_lf() {
    assert_eq!(
        layout_text("AB\r\nCD", Some(20), TextAlignment::Left).unwrap(),
        layout_text("AB\nCD", Some(20), TextAlignment::Left).unwrap()
    );
}

#[test]
fn zero_or_too_narrow_widths_are_explicit_errors() {
    assert!(layout_text("A", Some(0), TextAlignment::Left)
        .expect_err("zero width must fail")
        .contains("greater than zero"));
    assert!(layout_text("", Some(0), TextAlignment::Left)
        .expect_err("zero width must fail even for empty text")
        .contains("greater than zero"));
    assert!(layout_text("A", Some(5), TextAlignment::Left)
        .expect_err("width narrower than A advance must fail")
        .contains("narrower"));
}

#[test]
fn exact_width_word_does_not_carry_separator_into_next_line() {
    let layout = layout_text("aa bb", Some(12), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["aa", "bb"]);
    assert_eq!(
        layout
            .lines
            .iter()
            .map(|line| line.advance_width)
            .collect::<Vec<_>>(),
        vec![12, 12]
    );

    let trailing = layout_text("aa ", Some(12), TextAlignment::Left).unwrap();
    assert_eq!(texts(&trailing), vec!["aa"]);
}

#[test]
fn trailing_spaces_consumed_at_wrap_do_not_create_spurious_blank_lines() {
    let layout = layout_text("AB  ", Some(16), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["AB"]);
    assert_eq!(layout.height, GLYPH_HEIGHT);

    let with_newline = layout_text("AB  \nCD", Some(16), TextAlignment::Left).unwrap();
    assert_eq!(texts(&with_newline), vec!["AB", "CD"]);
    assert_eq!(with_newline.height, GLYPH_HEIGHT + LINE_ADVANCE);
}

#[test]
fn leading_spaces_are_preserved_across_wrap_boundaries() {
    let layout = layout_text("  i", Some(6), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec![" ", " i"]);
    assert_eq!(
        layout
            .lines
            .iter()
            .map(|line| line.advance_width)
            .collect::<Vec<_>>(),
        vec![4, 6]
    );

    let fits = layout_text(" ", Some(4), TextAlignment::Left).unwrap();
    assert_eq!(texts(&fits), vec![" "]);
    assert!(layout_text(" ", Some(3), TextAlignment::Left)
        .expect_err("width narrower than one space must fail")
        .contains("narrower"));
}

#[test]
fn overwide_separator_after_text_is_dropped_at_wrap() {
    let layout = layout_text("i i", Some(3), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["i", "i"]);
    assert!(layout_text(" i", Some(3), TextAlignment::Left)
        .expect_err("an overwide leading space must still fail")
        .contains("narrower"));
}

#[test]
fn unsupported_scalars_wrap_with_replacement_advances() {
    let layout = layout_text("é🙂", Some(6), TextAlignment::Left).unwrap();
    assert_eq!(texts(&layout), vec!["é", "🙂"]);
    assert_eq!(
        layout
            .lines
            .iter()
            .map(|line| line.advance_width)
            .collect::<Vec<_>>(),
        vec![6, 6]
    );
}
