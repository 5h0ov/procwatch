# Performance

All numbers below were measured on one machine: a 12-thread hybrid Intel laptop (Windows 11) with
an Intel integrated GPU and an NVIDIA discrete GPU. Expect different absolute values elsewhere.

## Direct3D 11 instead of OpenGL (2026-12-29)

Same build, same PC, window open, drawn by the Intel GPU: 65 MB of private memory with Direct3D 11,
84 MB with OpenGL (`PROCWATCH_RENDERER=opengl`). A frame takes about the same time (0.8 ms and
1.0 ms on average).

On a desktop with an NVIDIA card, NVML (~20 MB) now stays loaded, so the card's power is always
counted. On a laptop it's loaded only while something uses the card.

## Now (2026-11-30, release, 1 s refresh, ~500 processes, not administrator)

Measured over 90 s after a 25 s warm-up, twice each, alternating (a single minute is too noisy on
a PC in use: one run read 5% where repeats read 1.2–1.7%).

| Measure | Value |
|---|---|
| Start to first frame with data (warm) | 0.5–0.7 s (the first start after installing or rebooting is slower while Windows loads the exe and drivers) |
| CPU, window open | 2.5% of one core |
| CPU, minimised (still collecting) | 1.2–1.7% of one core |
| Private working set, window open / minimised | 59–61 MB / 48–50 MB, flat over the runs |
| Frames while minimised | 5 in 30 s (none for data updates) |
| Exe size | 11 MB |

Since 2026-11-02, CPU went up and memory went down. Not from fans: without administrator this
laptop's fans aren't readable, which is found once at start, so they cost nothing here (as
administrator they're read every 10 s while no page shows them). Per tick while hidden
(`tick_cost`), Windows' process query went from 5–7 ms to ~8 ms and the hardware readers from
2.4 ms to ~5 ms; which reading grew isn't pinned down yet.

## 2026-11-02 (release, 1 s refresh, ~500 processes, busy laptop)

| Measure | Value |
|---|---|
| Start to first frame / first frame with data | ~130 ms / ~490 ms |
| CPU while hidden in the tray (still collecting) | 0.7–0.9% of one core (was 1.5–2.3%) |
| Private memory while hidden | 64–67 MB, flat over time |
| Exe size | 11 MB |

Per tick (`examples/tick_cost.rs`, window open / hidden): Windows' process query 5–7 ms, system and
power 0.5 ms, rates and labels 0.3 ms, tree 0.5 ms, hardware readers 16 ms / 2.4 ms. With the
window open most of the hardware time is the battery driver (~15 ms a tick, waiting on the embedded
controller) and drive temperatures (~40 ms every 5 s); GPU counters are ~1–3 ms, most of it
Windows formatting ~600 engine instances.

What changed:
- **Hidden means fewer display-only readings** (`set_watched`, from window visibility): the battery
  driver is asked once a minute instead of every tick (Windows' smoothed rate meanwhile), CPU
  temperatures every 10 s instead of 2 s, drive temperatures every minute and drive facts every
  2 minutes. Showing the window goes back to full readings on the next tick. Everything the energy
  ledger, app history and Recorder use (CPU, power, disk, per-process GPU use for splitting
  integrated-GPU power) is still read every tick.

Where the memory goes (private bytes while hidden): ~45 MB is the window itself, mostly the OpenGL
driver (Intel's here) and egui's fonts, kept while hidden; ~11 MB is Intel Dynamic Tuning's client
library (CPU package temperature), which stays mapped even after closing it, so it isn't unloaded
while hidden; process, system and power readers ~6 MB. The 2026-10-28 build measures the same
~65 MB on the same machine today, so the gap to the 41 MB of Plan 1 is the machine and drivers, not
growth: no per-PID map keeps exited processes (rates, labels, process details and sorting all drop
them), histories are fixed at 300 points, and memory stays flat over minutes.

## Earlier (2026-10-28, release, 1 s refresh, ~550–650 processes, busy laptop)

| State | CPU (one core) |
|---|---|
| Window open, Overview | 1.6–1.8% |
| Minimised or in the tray (nothing drawn, still collecting) | ~1.25% |

Per tick: Windows' process query 4.5–5 ms (the same call Task Manager makes), our process handling
~0.5 ms, GPU counters ~1.2 ms, CPU/disk/network/battery < 0.5 ms, one UI frame ~1–2.5 ms plus
OpenGL present.

What got it here:
- **One frame per data update.** egui answers an immediate repaint request with two frames ("to let
  things settle"); the collector asks for a repaint 1 ms later instead, which gives one.
- **Nothing drawn while minimised or in the tray** (`window_showing` check before repainting).
- No egui animations; NVML loaded only while a page shows its numbers.

What's left is mostly Windows' own counters and presenting one frame a second. Going lower would
mean redrawing only changed parts, which egui (immediate mode) doesn't offer.

`--debug-frames` lists repaint causes and counts "no cause, no input" frames: if those climb
towards one per update again, something has brought the second frame back.

# History

## Plan 1

Measured 2026-10-25 on the same laptop (12 logical CPUs, Windows 11), release build,
1 s refresh, Overview open, ~600 processes. The machine was busy during measurement
(an editor, other apps, builds), which inflates the numbers.

| Budget (spec §9) | Target | Measured | Result |
|---|---|---|---|
| Binary size | < 30 MB | 8.6 MB | pass |
| Start to first frame with data | < 500 ms | median 416 ms (first frame ~90 ms) | pass |
| Private memory | < 60 MB | avg 40.8 MB, max 41.9 MB (5 min) | pass |
| Average CPU | < 1% of one core | 2.2% of one core (0.18% of the machine) | **miss** |
| Frames > 16 ms while scrolling 30 s | 0 | 0 of 4,498 (worst 4.5 ms) | pass |

## Where the CPU goes (per second, 1 s refresh)

- Collector: ~6–7 ms. Almost all of it is `NtQuerySystemInformation(SystemProcessInformation)`
  returning ~600 processes and their threads (`examples/tick_cost.rs`). Rates, roles, power and the
  tree together are < 1.5 ms.
- UI: 2 frames per update (egui renders one follow-up frame after each change), ~1.4 ms to build
  each, plus OpenGL rendering and present.

Ideas for the later performance pass: skip the follow-up frame when nothing changed, cache text
layout for unchanged cells, and sample thread-level data less often.

## How to reproduce

- Startup: `procwatch.exe --measure-startup out.txt`
- Frame times: `procwatch.exe --debug-frames out.txt` (written on exit)
- Collector cost: `cargo run --release -p procwatch-platform --example tick_cost`

## Plan 2: hardware sampling

Hardware step per tick (GPU counters, NVML, CPU clocks, disks, network, battery; temperatures every 2 s): **~1.75 ms** (release).
First version was ~20 ms; network adapter listing (~7 ms) is now done every 30 s and the per-tick read uses `GetIfEntry2` per known adapter; ACPI and IPF temperature reads (~1 ms each) moved to every 2 s.

## Plan 2 results (2026-10-26, release, 1 s refresh, Overview open, ~550 processes, busy machine)

| Budget | Target | Plan 1 | Plan 2 | Result |
|---|---|---|---|---|
| First frame / with data | < 500 ms with data | 90 / 416 ms | ~130 / ~530 ms | data slightly over |
| Private memory | < 60 MB | 40.8 MB | **74.6 MB** (max 76.0) | **miss** |
| Average CPU | < 1% of one core | 2.2% | **3.4%** | **miss** |

Memory grew with the hardware readers (NVML, Intel IPF client with JSON, DXCore/DXGI, per-device
histories for ~60 series). CPU grew with hardware sampling (~1.75 ms/tick) and the larger UI. Both
are queued for the dedicated performance pass (ideas: lighter history storage, sample GPU per-process
counters every 2 s, skip the follow-up egui frame).

## Performance pass after Plan 2 (2026-10-26)

| Budget | Target | Before | After |
|---|---|---|---|
| Private memory | < 60 MB | 74.6 MB | **54.6 MB** (max 55.6) — pass |
| Average CPU | < 1% of one core | 3.4% | **1.9%** — still over |

Changes: NVML (~20 MB) now loads only while the GPU or Sensors page is open and unloads a minute
later; egui fade animations off (scrollbar fades kept redrawing after every data update). Remaining CPU
is mostly the process list sample (~5 ms/tick, Windows listing ~550 processes and their threads) and
drawing; next ideas: sample threads less often, cache text layout.
