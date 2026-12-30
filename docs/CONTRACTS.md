# v0.1 handoff contracts

Start from [demo.json](../examples/demo.json). The bootstrap executable is an independent oracle for that fixed scene. The planned parser must produce identical frames. v1 is UTF-8 JSON. Use named fields, reject unknown node kinds and unsupported versions, and include the failing field in every error.

## Cross-lane agreements

- **canvas** owns Frame. Use Frame::new(width: u32, height: u32) -> Result<Frame, String>, width(), height(), bytes() -> &[u8] and bytes_mut() -> &mut [u8]. Tightly packed straight RGBA8, sRGB, row-major. Check dimensions and overflow before allocation. Start with 8192 per axis and 16,777,216 pixels maximum.
- **geometry** owns Rect { x: i32, y: i32, width: u32, height: u32 }. Top left origin, +Y down, end exclusive. Widen to i64 before addition. **raster** owns coverage and render_frame(scene: &Scene, index: u32) -> Result<Frame, String>. Span ends exclusive. Never spawn an encoder from raster.
- **color** owns parse_hex(&str) -> Result<[u8; 4], String> for #RRGGBB and #RRGGBBAA. **blend** owns over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4]. Reference v1 uses straight sRGB code values for source-over, nearest integer, transparent black at zero alpha. Record other blend spaces explicitly.
- **scene** owns Scene with width, height, fps, frames (u32), background (String) and nodes in painter order. parse(&str) -> Result<Scene, String>. Adopt serde and serde_json in this lane only, with the lockfile. Reject fps outside 1..=240, zero frames, nonfinite values and duplicate IDs. No remote assets. **motion** owns sample(keys: &[(u32, f64)], frame: u32) -> Result<f64, String>. Frame numbers start at 0 and end before frames. Keys strictly increase. Clamp outside, interpolate linearly inside. Round down when snapping animated rect origins.
- **image** owns PNG input and reusable scaling. Coordinate adding the png crate with scene. **text** owns layout and glyph runs. Only original or documented redistributable fixtures. No host-font dependence in golden tests.
- **encode** accepts frames in presentation order via a bounded streaming interface. Provide a PNG path and FFmpeg raw RGBA input with explicit dimensions and rate. Validate even dimensions for yuv420p. No shell strings. Only write to an explicit output root, handle partial writes, and reap child processes. **parallel** schedules independent frames, passes them to one ordered sink and caps in-flight buffers.
- **cache** owns renderer/schema version, asset bytes, canonical settings and ordered node fingerprints. Use half-open frame ranges. Cache raw or lossless frames before encoding. Fall back to a clean render on any uncertainty. No deletion outside the owned cache. **inspect** returns stable JSON diagnostics with version, code, severity, node, path, frame and hint.
- **cli** owns src/main.rs and src/cli.rs. Keep bootstrap. Target commands are flash frame SCENE --at INDEX -o FILE, flash render SCENE -o FILE, flash inspect SCENE --json. Diagnostics on stderr unless JSON requested. Exit 0 success, 2 invalid arguments or scene, 1 runtime failure. **bench** owns docs/bench/, examples/bench/ and benchmark reports. Measure total export and render-only separately.

## Scope limits

No browser, GPU, arbitrary JavaScript, network rendering, user-provided executable code, audio synthesis, API calls, npm publishing or full HTML/CSS compatibility. Keep shared manifests small. Use std first. Coordinate any additional dependency through review. No unbounded cache, allocation or retries.

Each lane documents public signatures in rustdoc in its own module. Tests import flash_render::<lane>. Integration points move through a small reviewed PR. If a contract is incomplete, add a minimal fixture and state the assumption in the PR before expanding scope.
