# FLASH · CPU motion graphics

[![Linux verification](https://github.com/Duylamneuuu/flash-render/actions/workflows/ci.yml/badge.svg)](https://github.com/Duylamneuuu/flash-render/actions/workflows/ci.yml)

A Rust experiment in rendering 2D motion graphics on a small VM. The first target is a simple one — change a single caption, reuse the unaffected frames, and get pixel-identical output to a clean render. No browser or GPU required.

**Bootstrap stage.** The executable currently draws an animated orange square on a dark field. The JSON scene format, arbitrary renders and caching are planned. FFmpeg is a separate dependency. There are no performance claims yet.

## Make the first clip

Use Linux, stable Rust (1.88+), Python 3.10+, Git, FFmpeg with libx264 and ffprobe. Run from the repository root in Bash.

```bash
mkdir -p out
set -o pipefail
cargo run --locked --quiet -- bootstrap | ffmpeg -v error -f rawvideo -pix_fmt rgba -s 160x90 -r 24 -i pipe:0 -an -c:v libx264 -pix_fmt yuv420p out/hello.mp4
bash scripts/check.sh
```

This is one second, 24 frames. The smoke test encodes the stream and checks the decoded frame count. The Rust test checks pixel positions.

## Run the campaign

[Start Devin Cloud](docs/START.md) · [Worker instructions](AGENTS.md) · [Contracts](docs/CONTRACTS.md) · [Milestones](https://github.com/Duylamneuuu/flash-render/milestones) · [Issues](https://github.com/Duylamneuuu/flash-render/issues) · [Plan source](plan/tasks.txt)

15 independent starting cards, 90 total. Dates are targets in Vietnam time. A card unlocks as soon as its dependencies land. The target is a CLI release candidate. Publishing is a separate owner decision.

| Stage | Target | Acceptance |
|---|---|---|
| [M1](https://github.com/Duylamneuuu/flash-render/milestone/1) | Jan 4, 2027 | Tested frame, color, timing, geometry, IO and scheduling primitives |
| [M2](https://github.com/Duylamneuuu/flash-render/milestone/2) | Jan 9 | JSON to moving rectangles, PNG and MP4 |
| [M3](https://github.com/Duylamneuuu/flash-render/milestone/3) | Jan 14 | Compositing, captions, sprites and timeline |
| [M4](https://github.com/Duylamneuuu/flash-render/milestone/4) | Jan 19 | Reuse unaffected frames with byte-identical raw output |
| [M5](https://github.com/Duylamneuuu/flash-render/milestone/5) | Jan 24 | Agent diagnostics, preview sheet, skill and resource limits |
| [M6](https://github.com/Duylamneuuu/flash-render/milestone/6) | Jan 29 | Stress results, packaging and reproducible report |

```bash
python3 scripts/worker.py status
```

Git on origin/main is authoritative for queue state. Only dedicated trusted clones with push access should claim. External contributors should discuss a card in its issue first.

## Performance policy

Compare identical scenes, inputs, dimensions, fps and encoder settings on a named CPU. Measure cold and warm wall time, peak RSS, output bytes, frames reused and decoded frame count. Report renderer and encoder time separately. See [contracts](docs/CONTRACTS.md).
