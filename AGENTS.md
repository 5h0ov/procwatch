# Notes for coding agents

Start with [CONTRIBUTING.md](CONTRIBUTING.md): the map of the code, how to build and check, and the
rules. On top of those:

- Run all checks in CONTRIBUTING.md before calling something done.
- A running procwatch locks the exe: `taskkill /IM procwatch.exe /F`, rebuild, relaunch.
- Launch test runs with `--no-focus` so the person at the PC keeps their focus.
- Back up `%APPDATA%\procwatch\config\settings.toml` before a test run and restore it after.
- Take screenshots with `PrintWindow` (the window stays where it is); never cover the screen or
  move the mouse without saying so. Screenshots show names, paths and running apps: never commit
  them.
- Edit files with an editor tool, not sed/perl one-liners (escaping breaks code silently).
- Reuse `widgets/` before drawing anything new; if you find two copies of something, merge them.
