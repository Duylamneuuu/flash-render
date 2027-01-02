# Text font support boundary

The diagnostic caption font is an original 5x7 bitmap design embedded in `src/text.rs`. It is deterministic across hosts and never uses system fonts, Unicode shaping, normalization, locale behavior or network assets.

## Supported characters

Exactly the 95 printable ASCII scalar values U+0020 through U+007E are supported. The authoritative regression table is `fixtures/text/font-support.tsv`; each row is hexadecimal codepoint, bitmap ink width and horizontal advance in unscaled bitmap pixels.

`\n` is a hard line separator rather than a glyph. A trailing `\r` on each hard line is ignored so CRLF input measures and renders the same as LF. Other control characters are not supported glyphs.

## Unsupported strings

Every other Unicode scalar value is unsupported, including ASCII controls, Latin-1 letters, Vietnamese accents, combining marks and emoji. Unsupported input is not rejected and no panic or host-font fallback occurs: each unsupported scalar independently uses the `?` replacement bitmap, ink width 5 and advance 6. Multi-scalar graphemes are not combined, so a sequence such as `☀️` produces one replacement glyph for each scalar.

Rendering continues with replacement glyphs. `measure_line` and `rasterize_text` expose replacement counts, while `diagnose_text` reports distinct unsupported characters with the caller-supplied node ID, first position and occurrence count. Callers that require lossless captions must inspect those diagnostics and replace unsupported text; the renderer intentionally does not substitute a visually similar Unicode or host font.

## Caption regression samples

- `fixtures/text/ascii-banner.txt`: fully supported multiline ASCII caption.
- `fixtures/text/utf8-fallback.txt`: realistic UTF-8 Vietnamese/emoji caption exercising graceful replacement.
- `fixtures/text/crlf-caption.txt`: CRLF caption that must match LF metrics and produce no unsupported carriage-return glyph.

Run the boundary regression suite with:

```bash
cargo test --locked --test text_font_boundary
```
