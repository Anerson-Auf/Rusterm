# Terminal frames with 30 tabs

The GPUI test opens 30 populated terminal tabs. Each tab fills its visible rows with ANSI text. The session runtime stays parked so the test can feed identical output to every terminal without starting a shell.

| Operation | Baseline p95 (ms) | Cached rows and virtual tabs p95 (ms) |
| --- | ---: | ---: |
| Redraw unchanged text | 6.96 | 3.25 |
| Update the cursor row | 7.09 | 3.03 |
| Switch tabs | 7.26 | 3.50 |
| Append a line and scroll | 7.26 | 3.33 |

Each value is the median of three runs of 120 frames per operation. The timer starts before the workspace update and stops when the GPUI test frame returns. Network latency, shell startup and presentation on a physical display are outside this measurement.

Windows x64, Ryzen 9 9950X3D, unoptimized Rust test profile. The test window is 1140 by 744 at 200% scale, with a 124 by 30 terminal grid.

## Repeat the comparison

Run the same command at `689cb7b` and `b5d0112` to reproduce the table. The test prints microseconds for each operation. Later builds measure font metrics and can fit a different number of rows and columns in the same window. Check the printed grid dimensions before comparing timings.

```sh
cargo test --locked -p app --bin app measure_terminal_frames -- --ignored --nocapture --test-threads=1
```

The terminal keeps prepared rows for the visible grid. Background tabs parse output and defer text layout until they become visible. A new scale factor, palette, grid size or shell forces a fresh layout. The tab strip mounts only the visible range with a small buffer. Ctrl+Tab and Ctrl+Shift+Tab bring the selected tab into view.
