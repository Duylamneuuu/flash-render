# Geometry transform and clipping invariants

Reproducible seed: `0x6a09e667f3bcc909` (`INVARIANT_SEED` in `tests/geometry_invariants.rs`).

Run:

```bash
cargo test --locked --test geometry_invariants
```

The deterministic corpus uses xorshift64* output derived only from that seed. It covers:

- 2,048 affine transform cases: conservative corner bounds, representability errors and inverse round trips.
- 1,024 rectangle intersection cases: brute-force end-exclusive pixel-set equality and commutativity.
- 2,048 nested group cases: independently composed two-level transforms, propagated conservative clips and viewport containment.
- 512 moving endpoint cases: previous/current dirty-region coverage, debug-overlay guide bounds and viewport clipping.

Result for this release candidate: zero deviations. There are therefore no minimized deviation inputs to publish. If a future run fails, minimize the printed seed/case input, add it as a named regression test before changing implementation code, and record the minimized input here. The seed must not be changed to hide a deviation.

Existing minimized boundary regressions retained in the focused suites include the exact fractional-edge rounding case and the near-quarter-turn integer-quotient case in `tests/geometry_affine.rs`.
