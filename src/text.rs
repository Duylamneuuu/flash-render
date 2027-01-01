//! Deterministic bitmap text metrics and rasterization for diagnostic captions.
//!
//! FLASH uses an original bitmap-font design owned by this repository. Metrics
//! and bitmaps never depend on host fonts, locale, shaping, or platform
//! libraries. The design is a 5x7 bitmap grid with one-pixel horizontal
//! spacing encoded in each advance. Unsupported scalar values, including ASCII
//! control characters, use the same width, advance, and bitmap as the
//! replacement glyph `?` and are counted as replacements.

use crate::canvas::Frame;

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
