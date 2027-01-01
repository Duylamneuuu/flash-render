# Color and blending assumptions

FLASH v1 stores frames as tightly packed straight RGBA8 bytes in sRGB code space. Alpha is coverage, not an sRGB light intensity.

- `parse_hex` accepts only `#RRGGBB` and `#RRGGBBAA`; omitted alpha is opaque.
- Source-over and multiply blending use straight sRGB code values and round to nearest integer. Multiply is not a linear-light or perceptual blend.
- Color ramps interpolate RGB channels in linear light using the standard sRGB transfer curve. Alpha interpolates linearly as coverage.
- `contrast_ratio` is defined only for solid opaque foreground/background pairs. Any transparency is an error because the rendered contrast depends on composition outside the color lane.
- Premultiplied RGBA8 is a quantized intermediate. Zero-alpha colors are canonical transparent black `[0, 0, 0, 0]`; color information in a fully transparent input is intentionally not preserved.

## Round-trip error report

Opaque colors round trip exactly through straight -> premultiplied -> straight RGBA8. Semi-transparent colors can quantize. An exhaustive check of every `(channel, alpha)` pair (`256 * 255` semi-transparent cases) has a worst single-channel round-trip error of **127**. The worst cases are alpha `1` with channel `127` (premultiplies to `0`) or channel `128` (premultiplies to `1` and unpremultiplies to `255`).

The worst case is visually bounded by the very low alpha but is not bit-exact. Callers that need exact semi-transparent colors must keep straight RGBA8 or a higher-precision intermediate. Near-black opaque samples and canonical transparent black are locked in `tests/color_reference.rs`.
