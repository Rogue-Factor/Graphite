# Linux desktop drawing experiments

This branch starts from Graphite commit `d7e5edd`. The changes were developed with an AI coding agent, OpenAI Codex, for personal use. This is an independent experiment. Keep backups of artwork when testing.

## Try it

With the project dependencies installed, build the **desktop-performance** branch with `cargo build --release -p graphite-desktop`. For a quick regression check, run `cargo test --release -p graphite-editor --lib test_freehand`. All 20 matching tests passed locally on the tested source.

- **Pen (P)** keeps the latest idle mouse position and flushes it before input boundaries. Visible anchors are grouped in viewport cells with nearby lookup and matching result reuse. The index is refreshed when the metadata generation or viewport transform changes.
- **Freehand (N)** keeps distinct samples during a drag, draws a temporary overlay, and commits a batch of vector edits on release. Escape discards the buffer. The preview follows the stroke width, caps, joins and miter limit.
- **Smooth** defaults on. It fits cubic Bézier curves incrementally and preserves endpoints and detected corners. Turn it off for a polyline.
- **Ultra Smooth** defaults off. It enables Smooth and applies a stronger distance-based filter on release. The final line can depart from the preview, round intentional corners and lose small details.

The buffered path covers new solid, unfilled strokes with overlays visible. Dashes, fills, hidden overlays, continuation and Shift-append use the earlier path. The desktop preview deadline is fixed at 240 Hz and is independent of the browser UI clock. Adapting it to other displays and checking tablet behavior remain open work.

### Optional AMD workaround

On the tested native Wayland setup, Graphite disabled accelerated CEF UI frames at startup. With XWayland available, run `desktop/experiments/xwayland-launch.sh /path/to/graphite` from the repository root. This runs only the supplied program with the X11 session hint and the AMD and RADV nodcc flags. The combination worked locally. Individual flags have not been isolated.

## What the measurements cover

These are instrumented release builds on Arch Linux with KDE Plasma, XWayland, a Radeon RX 7800 XT and RADV. A synthetic replay sent 1,000 mouse moves per second into the app queue after six zoom steps on one drawing. The main display ran at 3840 × 2160 and 239.99 Hz with a 3840 × 2119 client area. Some trials overlapped compilation. The replay code and private drawing are excluded.

| Experiment | Result |
| --- | --- |
| [Pen queue, separate 60 Hz session](benchmarks/graphite-profile.csv) | Across three runs per mode, keeping the newest adjacent hover reduced p95 queue wait from 4.64–4.68 seconds to 1.25–1.98 ms. |
| [Pen lookup and preview timing](benchmarks/graphite-240hz.csv) | Indexing reduced median dispatch from 2.096 to 0.031 ms. Three combined runs averaged 240 updated viewport submissions/s with a worst gap of 5.40 ms. |
| [Freehand, 12 seconds](benchmarks/graphite-freehand.csv) | The Pen-only build dispatched 2,893 of 12,000 moves during the replay. Two completed buffered runs retained 12,000 anchors. One earlier trial ended prematurely at 11,076 points for an unknown reason. |
| [Freehand with fitting and paced previews](benchmarks/graphite-smooth.csv) | Three runs processed all 12,000 moves and committed 311 anchors. Release dispatch fell from 36.8–40.7 ms to 11.1–12.2 ms. The worst gap was 5.48 ms. |

Application submissions can exceed the display refresh rate. These runs do not establish locked 240 Hz, physical mouse latency or compositor scanout. Release dispatch excludes subsequent rendering. Ultra Smooth was measured separately. Its filter alone took a median 0.25 ms over 101 iterations on 12,000 samples. On a separate 2,039-point drawing at one test zoom, maximum sample-to-curve distance increased from 0.95 to 2.04 viewport pixels with Ultra Smooth enabled.

## Road dragging

The Road tool keeps the latest left-button position for the next desktop preview and flushes pending input before release or a modifier change. It resolves the connected points once when translation starts. Freehand keeps its own sample buffer.

[Road replay data](benchmarks/road-drag.csv) compares dispatching every move (raw) with pacing enabled in the same instrumented build. Both modes cache road connectivity. Each pass dragged the same road for four seconds at 400% zoom using 1,000 synthetic moves per second. The primary monitor ran at 239.98 Hz with a 3840 × 2119 XWayland window. Three raw and two paced windows were confirmed visible at startup. Later hidden runs were excluded. The editor tests ran concurrently.

| Measurement | Every move | Paced |
| --- | ---: | ---: |
| Moves dispatched in four seconds | 4,000–4,001 | 967–968 |
| Longest gap between application updates | 20.26–43.33 ms | 8.28–9.87 ms |
| 99th percentile gap between viewport textures | 5.26–17.31 ms | 6.79–7.05 ms |

The longest raw gap included 38.29 ms between the end of a move dispatch and receipt of a viewport texture, followed by a burst of queued events. These measurements show lower worst-case stalls in this sample. The 99th percentile viewport gap was higher in both paced trials than in the two fastest raw trials. The logs do not identify the source of every pause or measure physical presentation.

In the CSV, move_dispatch and render measure call duration. dispatch_gap, viewport_gap and update_gap measure intervals between pointer dispatches, viewport texture messages and runtime update requests after rendering. The last column counts samples above one 240 Hz refresh interval. It cannot be used to count dropped frames.
