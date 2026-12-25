# procwatch

A fast, calm task manager for Windows with exact numbers: memory, CPU, GPU, disk, network and power
for every app, with process trees you can open to see which part of an app is using what. It's
light enough to leave running, its numbers are checked against Windows' own, and it comes with
`pw`, the same thing in the terminal.

![procwatch's Overview: hardware cards above the process list](docs/images/overview.png)

## Features

- **[Process list](docs/processes.md)**: grouped by app or flat, with icons, readable labels for
  helpers (`node.exe · Next.js dev`), search across names, PIDs and command lines, and columns you
  can pick, drag and resize, with system totals in the headers.
- **[Per-app GPU, power and network](docs/processes.md#gpu)**: which GPU an app uses
  (`GPU 1  6.3%`), an estimate of its watts, and its upload and download (as administrator).
- **[Actions](docs/processes.md#right-click-actions)**: end a task or a whole tree, priority,
  efficiency mode, open file location, dump file, search online, full command line in Details.
- **[Hardware pages](docs/hardware.md)**: CPU, memory, every GPU, disk, network adapter and
  battery, with live charts and details such as memory speed and slots, drive health, temperature
  and data written, battery wear, and fan speeds on supported laptops.
- **[Tools](docs/tools.md)**: sensors, power, connections, services, startup apps, users,
  installed apps, drivers, disk space, app history, a recorder, and CPU, disk and internet
  benchmarks.
- **[Your layout and look](docs/customizing.md)**: drag and resize cards, themes (including
  popular editor themes), blurred or see-through backgrounds.
- **[Task Manager replacement](docs/task-manager.md)**: optionally open procwatch with
  Ctrl+Shift+Esc; tray icon with a live summary; start at sign-in.
- **[Keyboard](docs/keyboard.md)**: everything works from the keyboard; tap Alt to show a key on
  every control.
- **[pw in the terminal](docs/terminal.md)**: the same numbers, a live full-screen view, and JSON
  for scripts.

Options and pages only appear when your PC supports them.

## Light on your PC

procwatch is built to stay out of the way: it opens in about half a second, uses about 2.5% of one
CPU core with the window open and under 2% minimised or in the tray, and 50–60 MB of memory.
Details in [docs/perf.md](docs/perf.md).

## Accurate

Numbers come from the same sources Windows' own tools use and are checked against them. Where a
value can only be estimated, such as one app's share of the power, it's labelled "Est." and the
tooltip explains how it's worked out. How each number is measured and checked:
[docs/accuracy.md](docs/accuracy.md).

## Install

Download from [Releases](https://github.com/5h0ov/procwatch/releases): the **installer** (Start
menu, `pw` on your PATH, updates in place) or the **portable zip** (unzip and run). Windows 10 and
11, 64-bit. Installing just for you needs no administrator rights.

- **SmartScreen:** procwatch isn't code-signed yet, so Windows may say "Windows protected your PC".
  Choose **More info → Run anyway**. Each release lists SHA-256 checksums to check your download.
- **Update:** click **Update available** in the title bar when a new version is out, then **Restart
  to update**. With the portable zip it opens the download page instead.
- **Uninstall:** from Windows' Installed apps; your settings stay in `%APPDATA%\procwatch`.

More in [Getting started](docs/getting-started.md).

## In the terminal

```
pw                      busiest apps by CPU
pw tui                  live full-screen view: filter, sort, group by app, end, set priority
pw -s mem -n 10         ten apps using the most memory
pw sys                  CPU, memory, power, GPUs, disks, network, battery
pw -w --json            one JSON object per line, every second
```

Every command and key: [docs/terminal.md](docs/terminal.md).

## Common questions

**Is it safe? Why does Windows warn me?**
The warning is because procwatch isn't code-signed yet, not because anything was found. Releases are
built from this repository by GitHub Actions, and you can check a download against
`SHA256SUMS.txt` with `certutil -hashfile <file> SHA256`.

**Does it need administrator rights?**
No. It asks only when an action needs them (stopping a service, ending a system process). Running
as administrator adds per-app network, fan speeds on laptops that restrict them, and fewer
prompts. See [Administrator](docs/task-manager.md#administrator).

**Does it send anything over the internet?**
One thing by itself: it asks GitHub for the latest version when it starts and every 6 hours while
open. GitHub sees your IP address, as with any web request; nothing about you or your PC is sent.
Turn it off with **Settings → Updates → Check for updates automatically**. The rest is only when
you ask: downloading an update, the Internet benchmark when you click Run, and **Search online**,
which opens a web search for a program's name in your browser. Connection addresses aren't looked up.

**Does it replace Task Manager?**
Only if you turn on **Settings → Open procwatch instead of Task Manager**. Untick it to undo;
uninstalling undoes it too. See [Task Manager](docs/task-manager.md).

**Why is a number different from Task Manager?**
Usually it's what's being measured. For example, procwatch's CPU % is processor time, as Windows'
performance counters report it; Task Manager's Processes tab shows "processor utility", which
scales with clock speed, so it can read higher or lower. See [docs/accuracy.md](docs/accuracy.md).

**Where are my settings? How do I reset them?**
In `%APPDATA%\procwatch\config\settings.toml`. **Settings → Reset layout** resets cards and
columns; **Reset all settings** resets everything except app history and recordings.

**Will it slow my PC down?**
It uses about 2.5% of one CPU core with the window open, under 2% minimised or in the tray, and
50–60 MB of memory. See [docs/perf.md](docs/perf.md).

**Linux or macOS?**
Windows only for now. Everything system-specific is in one crate, so other systems can be added
there.

## Documentation

- [Getting started](docs/getting-started.md): download, install, update, uninstall
- [Changelog](CHANGELOG.md): what changed in each release
- [The process list](docs/processes.md)
- [Hardware pages](docs/hardware.md)
- [Tools](docs/tools.md)
- [Customizing](docs/customizing.md): themes, layout, settings
- [Using procwatch instead of Task Manager](docs/task-manager.md): tray, sign-in, administrator
- [Keyboard shortcuts](docs/keyboard.md)
- [pw in the terminal](docs/terminal.md)
- [Accuracy](docs/accuracy.md): how numbers are measured and checked
- [Performance](docs/perf.md): how light procwatch is, measured

## Building

With [Rust](https://rustup.rs) installed:

```
cargo build --release
```

The code keeps everything system-specific in one crate (`crates/platform`), so Linux and macOS
support can be added there; the rest already builds on both. See [CONTRIBUTING.md](CONTRIBUTING.md)
for a map of the code and the rules.

## Code signing policy

Release files are built from this repository by GitHub Actions
([release workflow](.github/workflows/release.yml)), never on anyone's own PC, and each release
lists their SHA-256 checksums. Releases are unsigned for now (see [Install](#install) for the
Windows warning). We're applying for free code signing provided by
[SignPath.io](https://about.signpath.io/), with a certificate by
[SignPath Foundation](https://signpath.org/).

- Committers and approvers: [Shuvadipta Das](https://github.com/5h0ov). Every release is approved
  by hand before it's published.
- Only files built by the release workflow from this repository are signed.
- Privacy: procwatch collects no data about you or your PC. By itself it only asks GitHub for the
  latest version, at start and every 6 hours while open (GitHub sees your IP address, as with any
  web request; see [GitHub's privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)).
  Turn it off with Settings → Updates → Check for updates automatically. Anything else happens only
  when you ask: downloading an update from GitHub, the Internet benchmark
  ([Cloudflare](https://www.cloudflare.com/privacypolicy/)) when you click Run, and Search online,
  which opens your browser.

## Licence

Either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option. Icons are
[Lucide](https://lucide.dev) (ISC, `crates/app/assets/LUCIDE-LICENSE`).
