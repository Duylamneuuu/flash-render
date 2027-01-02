# Image import and scaling boundary

This note freezes the v0.1 image-lane behavior exercised by
`fixtures/image/release-fixtures.tsv` and `cargo test --locked --test image_release`.
The fixture bytes are original deterministic test data, not third-party artwork.

## Canonical pixels

Imported non-animated PNGs decode to tightly packed straight RGBA8 bytes in
row-major order. Missing alpha expands to opaque, grayscale expands to RGB, and
palette, low-bit-depth and 16-bit inputs are normalized by the PNG decoder to
8-bit channels. Explicit non-sRGB color metadata, ICC profiles, animation,
malformed chunks and CRC mismatches are rejected. Inputs without color metadata
are treated as the sRGB byte representation used by the canvas.

Nearest-neighbor scaling copies whole RGBA pixels. In particular, color bytes
stored underneath alpha zero remain unchanged by nearest-neighbor scaling.
Preview downsampling is different because it filters coverage: it uses exact
area-weighted premultiplied alpha. A filtered output whose rounded alpha is zero
is canonical transparent black `[0, 0, 0, 0]`; a no-resize preview is not
filtered and copies hidden RGB bytes exactly.

## Export fixture contract

The encoder consumes the same tightly packed straight RGBA8 frame bytes that
the fixtures compare. The release test therefore validates the complete image
lane handoff from project-rooted PNG import through decode and scaling to the
exact bytes supplied to export, without invoking FFmpeg or depending on host
software. Palette, grayscale, grayscale-alpha and RGB expansion fixtures lock
alpha canonicalization at decode time.

## Resource and corruption limits

Dimensions are validated before image allocation. The maximum axis is 8192 and
the maximum pixel count is 16,777,216 for decoded PNGs, scaled output and
preview bounds. Incorrect byte lengths, oversized axes, oversized pixel counts
and allocation failures return errors rather than panicking. The fixture corpus
includes an 8193-pixel axis case and a 4096×4097 pixel-count case; both are
rejected before image data is allocated.

Project asset paths must be portable relative paths beneath the canonical
project root. Corrupt imported files are not cached, so replacing the file and
retrying can succeed. Successful decoded and scaled entries retain immutable
bytes; scaled entries are byte-limited and include replacement fingerprints.

## Maintenance

When changing decode, scaling or alpha behavior, update
`fixtures/image/release-fixtures.tsv` in the same commit and run:

```sh
cargo test --locked --test image_release
bash scripts/check.sh
```

The fixtures intentionally do not cover color-space conversion, APNG playback or
host encoder availability; those remain outside the image lane and are handled
or rejected by their owning lanes.
