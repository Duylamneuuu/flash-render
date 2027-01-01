//! Deterministic bitmap text metrics for diagnostic captions.
//!
//! FLASH uses an original bitmap-font design owned by this repository. Metrics
//! never depend on host fonts, locale, shaping, or platform libraries. The
//! design is a 5x7 bitmap grid with one-pixel horizontal spacing encoded in
//! each advance. Unsupported scalar values, including ASCII control characters,
//! use the same width and advance as the replacement glyph `?` and are counted
//! as replacements by the line metrics.

/// Height of one bitmap glyph in pixels.
pub const GLYPH_HEIGHT: u32 = 7;
/// Vertical distance between successive line baselines in pixels.
pub const LINE_ADVANCE: u32 = 9;
/// Maximum bitmap width of a glyph in pixels.
pub const MAX_GLYPH_WIDTH: u32 = 5;

/// Width and horizontal advance of one glyph.
///
/// `width` is the maximum ink width in the bitmap cell. It is zero for space.
/// `advance` is the deterministic pen movement used when measuring text. The
/// final glyph's trailing spacing is included in line advance width, matching
/// bitmap terminal and diagnostic-caption conventions.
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
