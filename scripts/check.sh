#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
python3 -m unittest discover -s tests -p 'test_*.py'
cargo fmt --all -- --check
cargo test --locked --workspace
cargo clippy --locked --all-targets -- -D warnings
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo run --locked --quiet -- bootstrap | ffmpeg -v error -f rawvideo -pix_fmt rgba -s 160x90 -r 24 -i pipe:0 -an -c:v libx264 -pix_fmt yuv420p "$work/test.mp4"
test "$(ffprobe -v error -select_streams v:0 -count_frames -show_entries stream=nb_read_frames -of csv=p=0 "$work/test.mp4")" = 24
