//! Deterministic bitmap text metrics and rasterization for diagnostic captions.
//!
//! FLASH uses an original bitmap-font design owned by this repository. Metrics
//! and bitmaps never depend on host fonts, locale, shaping, or platform
//! libraries. The design is a 5x7 bitmap grid with one-pixel horizontal
//! spacing encoded in each advance. Unsupported scalar values, including ASCII
//! control characters, use the same width, advance, and bitmap as the
//! replacement glyph `?` and are counted as replacements.

use crate::canvas::Frame;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

/// Height of one bitmap glyph in pixels.
pub const GLYPH_HEIGHT: u32 = 7;
/// Vertical distance between successive line baselines in pixels.
pub const LINE_ADVANCE: u32 = 9;
/// Maximum bitmap width of a glyph in pixels.
pub const MAX_GLYPH_WIDTH: u32 = 5;

const GLYPH_ROWS: usize = GLYPH_HEIGHT as usize;
const FIRST_ASCII: usize = 0x20;
const ASCII_GLYPH_COUNT: usize = 0x7f - FIRST_ASCII;
const QUESTION_INDEX: usize = '?' as usize - FIRST_ASCII;

/// Row-bitmap font for printable ASCII. Each row uses the low five bits, with
/// bit 4 as the leftmost pixel and bit 0 as the rightmost pixel of a full-width
/// glyph. Narrow glyphs still begin at bit 4 so their ink is left-aligned at
/// the pen position. The table covers printable ASCII from space through `~`.
#[rustfmt::skip]
const ASCII_BITMAPS: [[u8; GLYPH_ROWS]; ASCII_GLYPH_COUNT] = [
    // space
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
    // !
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b00000, 0b10000],
    // "
    [0b01010, 0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000],
    // #
    [0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010],
    // $
    [0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100],
    // %
    [0b11000, 0b11001, 0b00010, 0b00100, 0b01000, 0b10011, 0b00011],
    // &
    [0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101],
    // '
    [0b10000, 0b10000, 0b10000, 0b00000, 0b00000, 0b00000, 0b00000],
    // (
    [0b01000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01000],
    // )
    [0b10000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b10000],
    // *
    [0b00000, 0b00100, 0b10101, 0b01110, 0b10101, 0b00100, 0b00000],
    // +
    [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
    // ,
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b10000, 0b10000],
    // -
    [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
    // .
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b10000],
    // /
    [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
    // 0
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    // 1
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    // 2
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
    // 3
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    // 4
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    // 5
    [0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110],
    // 6
    [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
    // 7
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    // 8
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    // 9
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
    // :
    [0b00000, 0b00000, 0b10000, 0b00000, 0b00000, 0b10000, 0b00000],
    // ;
    [0b00000, 0b00000, 0b10000, 0b00000, 0b00000, 0b10000, 0b10000],
    // <
    [0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010],
    // =
    [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
    // >
    [0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000],
    // ?
    [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100],
    // @
    [0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10000, 0b01110],
    // A
    [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
    // B
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
    // C
    [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
    // D
    [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
    // E
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
    // F
    [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
    // G
    [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
    // H
    [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
    // I
    [0b11100, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b11100],
    // J
    [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
    // K
    [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
    // L
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
    // M
    [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
    // N
    [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
    // O
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    // P
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
    // Q
    [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
    // R
    [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
    // S
    [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
    // T
    [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
    // U
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
    // V
    [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
    // W
    [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
    // X
    [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
    // Y
    [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
    // Z
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
    // [
    [0b11000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11000],
    // \
    [0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001],
    // ]
    [0b11000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b11000],
    // ^
    [0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000],
    // _
    [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
    // `
    [0b10000, 0b10000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
    // a
    [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
    // b
    [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b11110],
    // c
    [0b00000, 0b00000, 0b01111, 0b10000, 0b10000, 0b10000, 0b01111],
    // d
    [0b00001, 0b00001, 0b01111, 0b10001, 0b10001, 0b10001, 0b01111],
    // e
    [0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01111],
    // f
    [0b01100, 0b10000, 0b11100, 0b10000, 0b10000, 0b10000, 0b10000],
    // g
    [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b01110],
    // h
    [0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
    // i
    [0b10000, 0b00000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000],
    // j
    [0b01000, 0b00000, 0b01000, 0b01000, 0b01000, 0b01000, 0b10000],
    // k
    [0b10000, 0b10000, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010],
    // l
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b00000],
    // m
    [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
    // n
    [0b00000, 0b00000, 0b11110, 0b10001, 0b10001, 0b10001, 0b10001],
    // o
    [0b00000, 0b00000, 0b01110, 0b10001, 0b10001, 0b10001, 0b01110],
    // p
    [0b00000, 0b00000, 0b11110, 0b10001, 0b11110, 0b10000, 0b10000],
    // q
    [0b00000, 0b00000, 0b01111, 0b10001, 0b01111, 0b00001, 0b00001],
    // r
    [0b00000, 0b00000, 0b10100, 0b11000, 0b10000, 0b10000, 0b10000],
    // s
    [0b00000, 0b00000, 0b01111, 0b10000, 0b01110, 0b00001, 0b11110],
    // t
    [0b10000, 0b10000, 0b11100, 0b10000, 0b10000, 0b10000, 0b01100],
    // u
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10001, 0b01111],
    // v
    [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
    // w
    [0b00000, 0b00000, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
    // x
    [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
    // y
    [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
    // z
    [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
    // {
    [0b01000, 0b10000, 0b10000, 0b11000, 0b10000, 0b10000, 0b01000],
    // |
    [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000],
    // }
    [0b10000, 0b01000, 0b01000, 0b11000, 0b01000, 0b01000, 0b10000],
    // ~
    [0b00000, 0b00000, 0b01000, 0b10101, 0b00010, 0b00000, 0b00000],
];

/// Width and horizontal advance of one glyph.
///
/// `width` is the maximum ink width in the bitmap cell. It is zero for space.
/// `advance` is the deterministic pen movement used when measuring and laying
/// out text. The final glyph's trailing spacing is included in line advance
/// width, matching bitmap terminal and diagnostic-caption conventions.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct GlyphMetrics {
    pub width: u8,
    pub advance: u8,
    pub replacement: bool,
}

impl GlyphMetrics {
    const fn new(width: u8, advance: u8, replacement: bool) -> Self {
        Self {
            width,
            advance,
            replacement,
        }
    }
}

const REPLACEMENT: GlyphMetrics = GlyphMetrics::new(5, 6, true);

/// Return deterministic bitmap metrics for one scalar value.
///
/// Printable ASCII characters use the original FLASH bitmap metrics. Every
/// unsupported scalar value uses the `?` replacement metrics. There is no
/// Unicode shaping or normalization; multi-scalar graphemes are measured one
/// scalar value at a time.
pub fn glyph_metrics(value: char) -> GlyphMetrics {
    match value {
        ' ' => GlyphMetrics::new(0, 4, false),
        '!' | '\'' | ',' | '.' | ':' | ';' | '`' | '|' => GlyphMetrics::new(1, 2, false),
        '(' | ')' | '[' | ']' | '{' | '}' => GlyphMetrics::new(2, 3, false),
        'i' | 'l' => GlyphMetrics::new(1, 2, false),
        'j' => GlyphMetrics::new(2, 3, false),
        'I' | 'f' | 'r' | 't' => GlyphMetrics::new(3, 4, false),
        ' '..='~' => GlyphMetrics::new(5, 6, false),
        _ => REPLACEMENT,
    }
}

/// Return the deterministic 5x7 row bitmap for one scalar value.
///
/// Printable ASCII characters use their own glyphs. Unsupported scalar values
/// return the `?` bitmap. Bits are encoded exactly as documented for the
/// font: bit 4 is the leftmost pixel and a set bit marks ink.
pub fn glyph_bitmap(value: char) -> [u8; GLYPH_ROWS] {
    if (' '..='~').contains(&value) {
        ASCII_BITMAPS[value as usize - FIRST_ASCII]
    } else {
        ASCII_BITMAPS[QUESTION_INDEX]
    }
}

/// Metrics for one hard-wrapped source line.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct LineMetrics {
    pub advance_width: u32,
    pub scalar_count: u32,
    pub replacement_count: u32,
}

/// Aggregate metrics for a diagnostic caption.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TextMetrics {
    pub line_count: u32,
    pub max_advance_width: u32,
    pub height: u32,
}

/// Counts produced by bitmap text rasterization.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct RasterizedText {
    /// Number of destination pixels overwritten after clipping.
    pub pixels_written: usize,
    /// Number of scalar values rendered with the `?` replacement glyph.
    pub replacement_count: u32,
    /// Number of hard source lines visited, including empty lines.
    pub line_count: u32,
}

/// Measure one line without treating `\n` specially.
///
/// A trailing carriage return is ignored so CRLF input measures the same as
/// LF input. Other control characters use replacement-glyph metrics.
pub fn measure_line(line: &str) -> LineMetrics {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut metrics = LineMetrics {
        advance_width: 0,
        scalar_count: 0,
        replacement_count: 0,
    };
    for value in line.chars() {
        let glyph = glyph_metrics(value);
        metrics.advance_width += u32::from(glyph.advance);
        metrics.scalar_count += 1;
        metrics.replacement_count += u32::from(glyph.replacement);
    }
    metrics
}

/// Measure hard line breaks and maximum advance width for a caption.
///
/// Only `\n` starts a new line; CRLF is equivalent to LF. Empty lines are
/// counted, including the final empty line after a trailing `\n`. Height is
/// `GLYPH_HEIGHT` for one line plus `LINE_ADVANCE` for each additional line,
/// so the last line does not carry trailing vertical spacing.
pub fn measure_text(text: &str) -> TextMetrics {
    let mut line_count = 0u32;
    let mut max_advance_width = 0u32;
    for line in text.split('\n') {
        line_count += 1;
        max_advance_width = max_advance_width.max(measure_line(line).advance_width);
    }
    let height = if line_count == 0 {
        0
    } else {
        GLYPH_HEIGHT + LINE_ADVANCE * (line_count - 1)
    };
    TextMetrics {
        line_count,
        max_advance_width,
        height,
    }
}

/// Horizontal alignment inside a layout container.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

/// One visual line produced by deterministic text layout.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct LayoutLine {
    /// Visual-line text after wrapping. Spaces consumed at a wrap point are
    /// omitted, matching normal word-wrap separator behavior.
    pub text: String,
    /// Bitmap advance width of this visual line in unscaled pixels.
    pub advance_width: u32,
    /// Horizontal offset from the left edge of the layout container.
    pub x_offset: u32,
}

/// Deterministic wrapped and aligned text layout in unscaled bitmap pixels.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TextLayout {
    pub lines: Vec<LayoutLine>,
    /// Width of the alignment container. This is the explicit wrap width when
    /// present, otherwise the maximum unwrapped advance width.
    pub container_width: u32,
    /// Maximum visual-line advance width before alignment padding.
    pub max_advance_width: u32,
    /// Total bitmap height using the same rule as [`measure_text`].
    pub height: u32,
}

/// Structured failure produced while laying out text.
///
/// Line and scalar indices are zero-based within the original input after
/// splitting only on `\n`. They are intended for diagnostics; the display
/// text remains compatible with the original string error API.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TextLayoutError {
    /// A zero-width container cannot lay out even empty text.
    ZeroWidth,
    /// One required glyph cannot fit in the container at all.
    GlyphTooWide {
        hard_line: usize,
        scalar_index: usize,
        width: u32,
        advance: u32,
    },
}

impl std::fmt::Display for TextLayoutError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            TextLayoutError::ZeroWidth => {
                formatter.write_str("wrap width must be greater than zero")
            }
            TextLayoutError::GlyphTooWide { width, advance, .. } => write!(
                formatter,
                "wrap width {width} is narrower than one glyph advance {advance}"
            ),
        }
    }
}

fn wrap_hard_line(
    line: &str,
    width: u32,
    hard_line: usize,
) -> Result<Vec<String>, TextLayoutError> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.is_empty() {
        return Ok(vec![String::new()]);
    }
    if width == 0 {
        return Err(TextLayoutError::ZeroWidth);
    }

    let chars: Vec<char> = line.chars().collect();
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut cursor = 0usize;
    let mut line_width = 0u32;
    let mut last_wrap_space = None;
    let mut seen_non_space = false;

    while cursor < chars.len() {
        let value = chars[cursor];
        let advance = u32::from(glyph_metrics(value).advance);
        if line_width + advance <= width {
            if value == ' ' {
                if seen_non_space {
                    last_wrap_space = Some(cursor);
                }
            } else {
                seen_non_space = true;
            }
            line_width += advance;
            cursor += 1;
            continue;
        }

        if advance > width && (value != ' ' || !seen_non_space) {
            return Err(TextLayoutError::GlyphTooWide {
                hard_line,
                scalar_index: cursor,
                width,
                advance,
            });
        }

        if value == ' ' {
            if seen_non_space {
                let mut end = cursor;
                while end > start && chars[end - 1] == ' ' {
                    end -= 1;
                }
                lines.push(chars[start..end].iter().collect());
                let mut next_start = cursor;
                while next_start < chars.len() && chars[next_start] == ' ' {
                    next_start += 1;
                }
                start = next_start;
                cursor = next_start;
            } else {
                lines.push(chars[start..cursor].iter().collect());
                start = cursor;
            }
        } else if let Some(space_index) = last_wrap_space {
            let mut end = space_index;
            while end > start && chars[end - 1] == ' ' {
                end -= 1;
            }
            lines.push(chars[start..end].iter().collect());

            let mut next_start = space_index;
            while next_start < chars.len() && chars[next_start] == ' ' {
                next_start += 1;
            }
            start = next_start;
            cursor = next_start;
        } else {
            if cursor == start {
                return Err(TextLayoutError::GlyphTooWide {
                    hard_line,
                    scalar_index: cursor,
                    width,
                    advance,
                });
            }
            lines.push(chars[start..cursor].iter().collect());
            start = cursor;
        }
        line_width = 0;
        last_wrap_space = None;
        seen_non_space = false;
    }

    if start < chars.len() {
        lines.push(chars[start..].iter().collect());
    }
    Ok(lines)
}

/// Wrap and align text in unscaled bitmap pixels.
///
/// Explicit `\n` line breaks are always preserved, including empty and
/// trailing lines. With a wrap width, greedy word wrapping prefers the last
/// fitting space after non-space content; the separator spaces at that wrap
/// point are omitted. A word longer than the width is split at the largest
/// whole-scalar prefix that fits. Without a wrap width, hard lines are used as
/// written and alignment is relative to their maximum width. Width zero is an
/// explicit error rather than an unbounded split. Unsupported scalar values
/// retain their deterministic `?` replacement advance.
pub fn layout_text_detailed(
    text: &str,
    wrap_width: Option<u32>,
    alignment: TextAlignment,
) -> Result<TextLayout, TextLayoutError> {
    if wrap_width == Some(0) {
        return Err(TextLayoutError::ZeroWidth);
    }

    let mut visual_lines = Vec::new();
    for (hard_line_index, hard_line) in text.split('\n').enumerate() {
        match wrap_width {
            Some(width) => visual_lines.extend(wrap_hard_line(hard_line, width, hard_line_index)?),
            None => visual_lines.push(
                hard_line
                    .strip_suffix('\r')
                    .unwrap_or(hard_line)
                    .to_string(),
            ),
        }
    }

    let max_advance_width = visual_lines
        .iter()
        .map(|line| measure_line(line).advance_width)
        .max()
        .unwrap_or(0);
    let container_width = wrap_width.unwrap_or(max_advance_width);
    let line_count = visual_lines.len() as u32;
    let height = GLYPH_HEIGHT + LINE_ADVANCE * line_count.saturating_sub(1);
    let lines = visual_lines
        .into_iter()
        .map(|text| {
            let advance_width = measure_line(&text).advance_width;
            let slack = container_width.saturating_sub(advance_width);
            let x_offset = match alignment {
                TextAlignment::Left => 0,
                TextAlignment::Center => slack / 2,
                TextAlignment::Right => slack,
            };
            LayoutLine {
                text,
                advance_width,
                x_offset,
            }
        })
        .collect();

    Ok(TextLayout {
        lines,
        container_width,
        max_advance_width,
        height,
    })
}

/// Wrap and align text, returning the original string error representation.
///
/// New callers that need stable locations for diagnostics should use
/// [`layout_text_detailed`]. The string messages are unchanged.
pub fn layout_text(
    text: &str,
    wrap_width: Option<u32>,
    alignment: TextAlignment,
) -> Result<TextLayout, String> {
    layout_text_detailed(text, wrap_width, alignment).map_err(|error| error.to_string())
}

/// One unsupported scalar value found in a text node.
///
/// `first_line` and `first_column` are zero-based scalar positions after
/// splitting on `\n` and ignoring a trailing `\r` exactly like measurement
/// and rasterization. Distinct scalar values are reported once in first-use
/// order, with `occurrences` counting every rendered occurrence.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct UnsupportedGlyphDiagnostic {
    pub node_id: String,
    pub character: char,
    pub occurrences: usize,
    pub first_line: usize,
    pub first_column: usize,
}

/// Structured overflow cause suitable for a caller-owned diagnostic code.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TextOverflowCause {
    ZeroWidth,
    GlyphTooWide,
}

/// One layout-overflow failure attributed to a text node.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TextOverflowDiagnostic {
    pub node_id: String,
    pub cause: TextOverflowCause,
    pub hard_line: Option<usize>,
    pub scalar_index: Option<usize>,
    pub width: u32,
    pub advance: Option<u32>,
}

/// Text diagnostics exposed without depending on the inspect lane.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TextDiagnostics {
    pub unsupported_glyphs: Vec<UnsupportedGlyphDiagnostic>,
    pub overflow: Option<TextOverflowDiagnostic>,
}

/// Collect unsupported-glyph and layout-overflow diagnostics for one node.
///
/// The caller supplies the stable scene `node_id`; this text-lane API does
/// not need to know scene structure. Unsupported scalar detection matches
/// measurement and rasterization, including realistic multi-scalar UTF-8
/// input and CRLF normalization. Layout overflow is reported with the exact
/// hard-line and scalar index when one required glyph is wider than the
/// container. An empty node ID is rejected because downstream diagnostics
/// must remain attributable.
pub fn diagnose_text(
    node_id: &str,
    text: &str,
    wrap_width: Option<u32>,
    alignment: TextAlignment,
) -> Result<TextDiagnostics, String> {
    if node_id.is_empty() {
        return Err("node id must be non-empty for text diagnostics".to_string());
    }

    let mut diagnostics = TextDiagnostics::default();
    let mut first_seen = BTreeMap::<char, (usize, usize)>::new();
    let mut counts = BTreeMap::<char, usize>::new();
    for (line_index, hard_line) in text.split('\n').enumerate() {
        let measured = hard_line.strip_suffix('\r').unwrap_or(hard_line);
        for (column_index, value) in measured.chars().enumerate() {
            if !glyph_metrics(value).replacement {
                continue;
            }
            first_seen
                .entry(value)
                .or_insert((line_index, column_index));
            *counts.entry(value).or_insert(0) += 1;
        }
    }
    let mut ordered = first_seen
        .iter()
        .map(|(character, position)| (*position, *character))
        .collect::<Vec<_>>();
    ordered.sort_unstable();
    diagnostics.unsupported_glyphs = ordered
        .into_iter()
        .map(
            |((first_line, first_column), character)| UnsupportedGlyphDiagnostic {
                node_id: node_id.to_string(),
                character,
                occurrences: counts[&character],
                first_line,
                first_column,
            },
        )
        .collect();

    if let Err(error) = layout_text_detailed(text, wrap_width, alignment) {
        diagnostics.overflow = Some(match error {
            TextLayoutError::ZeroWidth => TextOverflowDiagnostic {
                node_id: node_id.to_string(),
                cause: TextOverflowCause::ZeroWidth,
                hard_line: None,
                scalar_index: None,
                width: 0,
                advance: None,
            },
            TextLayoutError::GlyphTooWide {
                hard_line,
                scalar_index,
                width,
                advance,
            } => TextOverflowDiagnostic {
                node_id: node_id.to_string(),
                cause: TextOverflowCause::GlyphTooWide,
                hard_line: Some(hard_line),
                scalar_index: Some(scalar_index),
                width,
                advance: Some(advance),
            },
        });
    }

    Ok(diagnostics)
}

/// Input for one cached laid-out text run.
///
/// `x` and `y` are validated scene positions but intentionally are not part
/// of the cache identity: translation does not change glyph layout or
/// metrics. `size` is a positive finite scale in units of the natural bitmap
/// font size and is part of the identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRunRequest<'a> {
    pub text: &'a str,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub wrap_width: Option<u32>,
    pub alignment: TextAlignment,
}

/// A scale-specific laid-out text run shared by cache entries.
///
/// `layout` remains in unscaled bitmap pixels so callers can combine it with
/// their own transformed pen position. The scaled aggregate dimensions are
/// precomputed and checked for finite results. There is deliberately no x/y
/// position in this value because one run can be reused at every translation.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub layout: TextLayout,
    pub size: f64,
    pub scaled_max_advance_width: f64,
    pub scaled_container_width: f64,
    pub scaled_height: f64,
}

impl TextRun {
    fn new(layout: TextLayout, size: f64) -> Result<Self, String> {
        fn scaled(value: u32, size: f64, name: &str) -> Result<f64, String> {
            let value = f64::from(value) * size;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(format!("scaled text {name} is not finite"))
            }
        }

        Ok(TextRun {
            scaled_max_advance_width: scaled(layout.max_advance_width, size, "advance width")?,
            scaled_container_width: scaled(layout.container_width, size, "container width")?,
            scaled_height: scaled(layout.height, size, "height")?,
            layout,
            size,
        })
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct TextRunKey {
    text: String,
    size_bits: u64,
    wrap_width: Option<u32>,
    alignment: u8,
}

/// Bounded deterministic cache for scale-specific laid-out text runs.
///
/// The key contains the text, size, wrap width and alignment, but never the
/// translation. Entries are shared immutably through `Arc`; eviction only
/// affects future lookups. At most `capacity` entries are retained, evicting
/// the oldest inserted entry when full.
pub struct TextRunCache {
    capacity: usize,
    runs: BTreeMap<TextRunKey, Arc<TextRun>>,
    insertion_order: VecDeque<TextRunKey>,
}

impl TextRunCache {
    /// Create an empty cache retaining at most `capacity` entries. Capacity
    /// zero is valid and computes every request without storing it.
    pub fn new(capacity: usize) -> Self {
        TextRunCache {
            capacity,
            runs: BTreeMap::new(),
            insertion_order: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.runs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    fn key(request: TextRunRequest<'_>) -> TextRunKey {
        let alignment = match request.alignment {
            TextAlignment::Left => 0,
            TextAlignment::Center => 1,
            TextAlignment::Right => 2,
        };
        TextRunKey {
            text: request.text.to_string(),
            size_bits: request.size.to_bits(),
            wrap_width: request.wrap_width,
            alignment,
        }
    }

    /// Return a shared run for `request`, laying it out once per cache key.
    ///
    /// Changing text, size, wrap width or alignment uses a different key and
    /// therefore lays out a fresh run. Changing only x/y reuses the exact
    /// same shared value and metrics. Invalid input is rejected before it can
    /// populate the cache.
    pub fn get_or_layout(&mut self, request: TextRunRequest<'_>) -> Result<Arc<TextRun>, String> {
        if !request.x.is_finite() || !request.y.is_finite() {
            return Err("text translation must be finite".to_string());
        }
        if !request.size.is_finite() || request.size <= 0.0 {
            return Err("text size must be finite and greater than zero".to_string());
        }

        let key = Self::key(request);
        if let Some(run) = self.runs.get(&key) {
            return Ok(Arc::clone(run));
        }

        let layout = layout_text(request.text, request.wrap_width, request.alignment)?;
        let run = Arc::new(TextRun::new(layout, request.size)?);
        if self.capacity == 0 {
            return Ok(run);
        }

        while self.runs.len() >= self.capacity {
            let Some(oldest) = self.insertion_order.pop_front() else {
                break;
            };
            self.runs.remove(&oldest);
        }
        self.insertion_order.push_back(key.clone());
        self.runs.insert(key, Arc::clone(&run));
        Ok(run)
    }
}

/// Rasterize hard-wrapped bitmap text into `frame` with raw overwrite
/// semantics.
///
/// `(x, y)` is the top-left pen position of the first line. Each additional
/// hard line starts `LINE_ADVANCE` pixels lower at the same x coordinate. Only
/// `\n` starts a line; a trailing `\r` on each source line is ignored to make
/// CRLF equivalent to LF. Glyph ink overwrites all four destination channels
/// with `color`; no blending or allocation occurs. Pixels outside the frame
/// are clipped and omitted from the returned write count. Unsupported scalar
/// values are drawn as `?`.
pub fn rasterize_text(
    frame: &mut Frame,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
) -> RasterizedText {
    let mut rasterized = RasterizedText::default();
    let mut line_y = i64::from(y);
    for line in text.split('\n') {
        rasterized.line_count += 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut pen_x = i64::from(x);
        for value in line.chars() {
            let metrics = glyph_metrics(value);
            let bitmap = glyph_bitmap(value);
            rasterized.replacement_count += u32::from(metrics.replacement);
            for (row, bits) in bitmap.iter().copied().enumerate() {
                for column in 0..u32::from(metrics.width) {
                    let mask = 1u8 << (MAX_GLYPH_WIDTH - 1 - column);
                    if bits & mask == 0 {
                        continue;
                    }
                    let pixel_x = pen_x + i64::from(column);
                    let pixel_y = line_y + row as i64;
                    if !(0..=i64::from(u32::MAX)).contains(&pixel_x)
                        || !(0..=i64::from(u32::MAX)).contains(&pixel_y)
                    {
                        continue;
                    }
                    if let Some(pixel) = frame.pixel_mut(pixel_x as u32, pixel_y as u32) {
                        pixel.copy_from_slice(&color);
                        rasterized.pixels_written += 1;
                    }
                }
            }
            pen_x += i64::from(metrics.advance);
        }
        line_y += i64::from(LINE_ADVANCE);
    }
    rasterized
}
