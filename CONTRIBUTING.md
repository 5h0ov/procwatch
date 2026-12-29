# Contributing to procwatch

A lightweight, accurate task manager in Rust + egui. Windows first; everything OS-specific sits behind a
trait in `crates/platform`, so Linux and macOS can be added there alone. This page is the map:
read it before exploring.

## Map

| Crate | What lives there | Rule |
|---|---|---|
| `core` | Data models, calculations, settings, file formats | No OS calls; builds and tests on any OS |
| `platform` | OS readers and actions behind traits: `windows/` is the real code, `unsupported.rs` the stubs | `lib.rs` is the only public face; every function needs a Windows impl **and** a stub |
| `cli` | `pw`, the terminal version: same collector, text or JSON | No UI code; formatting lives in `print.rs` |
| `window` | Opens the window and draws egui's output: Direct3D 11 on Windows (`direct3d/`), OpenGL elsewhere and as the fallback | Knows nothing about procwatch; the app talks to it through `App` and `run` |
| `app` | The egui UI | Draws and reacts only; OS calls only through `procwatch_platform` |

Where things are in `crates/app/src`:
- **The frame**: `app/mod.rs` (startup, frame loop), `app/routes.rs` (which page draws what,
  `--open` names), `app/window.rs` (sizing, blur, tray), `app/books.rs` (energy ledger, app
  history and Recorder, fed from the collector so they keep running while hidden). The collector
  itself is `crates/core/src/collector.rs`, on its own thread.
- **A new page**: `pages/<name>.rs`, add it to `Tool` in `sidebar.rs`, route it in
  `app/routes.rs`. Whether it shows is decided only in `Tool::available` / `Page::available`:
  OS features from `procwatch_platform::caps()`, hardware from the snapshot. Lists read in the
  background use `widgets/loader.rs`.
- **Shared pieces, never hand-rolled**: dialogs and panels `widgets/dialog.rs`; titles, spinner,
  hint, empty and "not supported" lines `widgets/text.rs`; copy menus `widgets/menu.rs`; choice
  rows, hover fill, icon buttons `widgets/controls.rs`; tooltips `widgets/tip.rs` (`Rich` for
  multi-part ones); search `widgets/search.rs`; program icons `widgets/icons.rs`; a process's
  name, icon and details `widgets/process_list` (`process_label`, `process_details`); dials
  `widgets/gauge.rs`; table headers and column order `widgets/columns.rs`; draggable cards
  `widgets/board.rs`. Check `widgets/` before drawing something twice.
- **Colours, fonts, icons**: `theme.rs`. Icons are a Lucide subset (`assets/README-icons.md`).
- **Process labels** ("Next.js dev" beside node.exe): `crates/core/src/roles/known.rs`.
- **Settings**: `crates/core/src/settings.rs` (`#[serde(default)]`: new fields need no migration).
- **What the system can do**: `procwatch_platform::caps()`, worked out once per session. Never
  `cfg!(windows)` in app, core or cli. Times in core are Unix ms; OS readers convert.
- **Admin actions**: `crates/core/src/elevated.rs` + `app/elevate.rs` (`or_elevate` retries with
  a permission prompt).

## Build and check

```
cargo build --release
cargo check --target x86_64-unknown-linux-gnu   # the cross-platform promise
cargo clippy --release -- -D warnings
cargo test -q
```

A running procwatch locks the exe: close it first.

Useful flags: `--open <page>` (start on a page), `--no-focus` (don't take focus),
`--debug-frames <file>` (repaint causes on exit), `--measure-startup <file>`. Set
`PROCWATCH_RENDERER` to `opengl` or `software` to draw without Direct3D on the graphics card, and
`PROCWATCH_DISABLE=nvml,adl,ipf,gpu` to turn hardware readers off. The examples in
`crates/platform/examples/` compare a reader with Windows' own tools.

## Rules

- **Exact data.** Numbers match Windows' own tools; when they can't, say why in a comment or
  tooltip. Estimates are labelled "(Est.)".
- **Light.** No new dependency unless it beats writing ~100 lines; prefer OS APIs. One frame per
  data update, none while hidden (`docs/perf.md`).
- **Secure.** Elevated actions go through `--elevated <action>`; links and folders never open
  elevated.
- **Only what the system supports is shown.**
- **Tests only for real bugs**: edge cases from real data, error paths, things that broke before.
  Name the bug in a comment above the test.
- **Comments say why**, in plain English. Every module starts with a `//!` line.
- Run `cargo fmt` before committing.

## Pull requests and the changelog

- One change per pull request, with a short description of what and why. CI (format, lints,
  tests on Windows, Linux and macOS) must pass.
- Commit titles start with what they are: `feat:`, `fix:`, `docs:`, `chore:` (e.g.
  `fix: battery page says "Fully charged" instead of "No data"`).
- If people using procwatch would notice the change, add a line under **Unreleased** in
  [CHANGELOG.md](CHANGELOG.md), in **Added**, **Changed** or **Fixed**, written for them (what
  they'll see, not how the code changed). The first one replaces the "Nothing yet" line.

## Releasing

1. Rename **Unreleased** in CHANGELOG.md to the new version and date (`## 0.1.2 (2026-12-20)`),
   and start a new **Unreleased** above it with the "Nothing yet" line.
2. Bump `version` in the workspace `Cargo.toml` (and let `Cargo.lock` follow).
3. Commit, push, and tag: `git tag v0.1.2 && git push origin v0.1.2`. The release workflow builds
   the installer, the portable zip and the checksums, and publishes that version's changelog
   section as the release notes.

## Docs

- `docs/accuracy.md`: how each number is measured and checked.
- `docs/perf.md`: CPU and memory costs and how to measure them.
