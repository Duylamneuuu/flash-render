# Bootstrap renderer baseline

This is a raw reproducibility baseline for the fixed bootstrap scene. It is not a speed claim and must not be compared with other scenes, machines, encoder settings or renderer versions without repeating the measurement under identical conditions.

## Environment

- Date: 2027-01-01 UTC
- CPU: Intel(R) Xeon(R) Platinum 8259CL CPU @ 2.50GHz
- OS: Ubuntu Linux
- rustc: `rustc 1.100.0 (0ef1bc386 2026-11-09)`
- cargo: `cargo 1.100.0 (3acc79c0c 2026-11-05)`
- Build profile: Cargo dev profile used by `cargo run --example bench`

## Measurement

| Field | Value |
|---|---:|
| Width | 160 px |
| Height | 90 px |
| Frames per render | 24 |
| Pixel format | RGBA8, row-major |
| Repeat count | 20 complete renders |
| Elapsed wall time | 255,913,327 ns |
| Output checksum | `a5d18db091fca725` |
| Checksum algorithm | FNV-1a 64 over one complete canonical output |

## Reproduce

```bash
cargo run --locked --quiet --example bench 20
```

The command prints JSON with `width`, `height`, `frames`, `repeats`, `elapsed_ns` and `checksum`. Elapsed time is expected to vary; the checksum must remain `a5d18db091fca725` for the unchanged bootstrap renderer.
