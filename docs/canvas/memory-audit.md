# Canvas frame memory audit

Frames are tightly packed straight RGBA8 bytes in row-major order. One frame uses exactly `width * height * 4` bytes. `Frame::new` validates zero dimensions, both axis limits, the total pixel cap and byte-size arithmetic before calling `try_reserve_exact`; invalid inputs therefore perform no frame allocation.

Hard limits:

- Maximum width: 8192 pixels
- Maximum height: 8192 pixels
- Maximum pixels: 16,777,216
- Maximum frame bytes: 67,108,864 (64 MiB)

## Reference peak working set

The reference streaming configuration is four workers, at most four in-flight output frames, one additional full-frame scratch buffer per worker and at least four frames in the scene. The canvas-owned upper bound is eight frame slots: four in-flight outputs plus four scratch frames. The table uses exact bytes; MiB uses 1,048,576 bytes.

| Reference size | Pixels | One frame | Peak canvas working set |
| --- | ---: | ---: | ---: |
| 1920x1080 | 2,073,600 | 8,294,400 bytes (7.91015625 MiB) | 66,355,200 bytes (63.28125 MiB) |
| 3840x2160 | 8,294,400 | 33,177,600 bytes (31.640625 MiB) | 265,420,800 bytes (253.125 MiB) |
| 8192x2048 | 16,777,216 | 67,108,864 bytes (64 MiB) | 536,870,912 bytes (512 MiB) |

`8192x2048` is the largest full-width frame accepted by the current limits. `8192x2049` exceeds the pixel cap by 8192 pixels and is rejected before allocation. A square `4096x4096` frame reaches the same 64 MiB pixel cap.

The audit covers only frame and full-frame scratch pixel buffers owned by the canvas lane. Thread stacks, encoded output, source assets, allocator bookkeeping and scene metadata are outside this bound and must be budgeted by integrations. Callers can calculate other configurations with `estimate_render_memory` and enforce a byte budget with `validate_render_memory_budget` before spawning workers.
