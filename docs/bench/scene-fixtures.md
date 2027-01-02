# Representative v1 bench scenes

These fixtures are deterministic inputs for later renderer benchmarks. They are not performance measurements and do not make speed claims. All use scene v1 rectangle nodes, opaque colors, sRGB RGBA8 output, zero-based frames and painter-order source-over composition.

| Fixture | Purpose | Dimensions | Timeline | Nodes | Motion |
| --- | --- | ---: | ---: | ---: | --- |
| `examples/bench/small.json` | Small smoke scene with background, static shapes and one moving rect | 64x36 | 12 fps, 12 frames | 3 | 1 animated node |
| `examples/bench/dense.json` | Dense overlapping grid for painter-order and clipping work | 96x54 | 24 fps, 24 frames | 24 | 6 animated nodes |
| `examples/bench/motion-heavy.json` | Motion-heavy scene with every node moving through the full timeline | 128x72 | 24 fps, 48 frames | 10 | 10 animated nodes |

## Reference pixel probes

Colors are straight RGBA8. The hex values below are `#RRGGBB` with implicit alpha `FF`; the background-only probes are also opaque because every fixture background is opaque.

### `small.json`

| Frame | X | Y | RGBA |
| ---: | ---: | ---: | --- |
| 0 | 5 | 7 | `#FFCC33FF` |
| 0 | 30 | 20 | `#A44830FF` |
| 0 | 10 | 30 | `#24482AFF` |
| 0 | 5 | 20 | `#102030FF` |
| 5 | 25 | 7 | `#FFCC33FF` |
| 5 | 10 | 7 | `#102030FF` |
| 11 | 49 | 7 | `#FFCC33FF` |
| 11 | 30 | 20 | `#A44830FF` |
| 11 | 10 | 30 | `#24482AFF` |

### `dense.json`

| Frame | X | Y | RGBA |
| ---: | ---: | ---: | --- |
| 0 | 3 | 3 | `#3A506BFF` |
| 0 | 13 | 3 | `#5C6B73FF` |
| 0 | 4 | 12 | `#6B4226FF` |
| 0 | 90 | 50 | `#081018FF` |
| 11 | 3 | 3 | `#3A506BFF` |
| 11 | 13 | 3 | `#5C6B73FF` |
| 11 | 4 | 12 | `#6B4226FF` |
| 23 | 3 | 3 | `#3A506BFF` |
| 23 | 13 | 3 | `#5C6B73FF` |
| 23 | 4 | 12 | `#6B4226FF` |
| 23 | 90 | 50 | `#081018FF` |

### `motion-heavy.json`

| Frame | X | Y | RGBA |
| ---: | ---: | ---: | --- |
| 0 | 4 | 10 | `#D62828FF` |
| 0 | 64 | 32 | `#9D4EDDFF` |
| 0 | 122 | 4 | `#EDF2F4FF` |
| 0 | 2 | 2 | `#050914FF` |
| 24 | 64 | 14 | `#D62828FF` |
| 24 | 100 | 37 | `#9D4EDDFF` |
| 24 | 61 | 20 | `#EDF2F4FF` |
| 24 | 2 | 2 | `#050914FF` |
| 47 | 122 | 18 | `#D62828FF` |
| 47 | 24 | 26 | `#9D4EDDFF` |
| 47 | 4 | 36 | `#EDF2F4FF` |
| 47 | 2 | 2 | `#050914FF` |

## Validation

`tests/bench_fixtures.rs` parses every fixture with the production scene validator, checks the intended representative shape and recomputes every probe with a small independent rectangle compositor built from the public canvas, geometry, motion, raster, color and blend contracts. It also rejects final-plus-one frames and out-of-bounds probe coordinates.

Run:

```bash
cargo test --locked --test bench_fixtures
```
