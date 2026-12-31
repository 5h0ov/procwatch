# In the terminal: pw

`pw` gives the same numbers as the procwatch app, in any terminal. It comes with procwatch.

## Installing

- **Installer:** leave **Add pw to PATH** ticked, then open a new terminal and type `pw`.
- **Portable zip** (or if you unticked it): run `pw.exe` from the procwatch folder, or add that
  folder to your PATH.

`pw -h` shows the help.

## Commands

| Command | What it shows or does |
|---|---|
| `pw` or `pw top` | The busiest apps (default) |
| `pw tui` (also `pw -i`) | A live full-screen view you can act on |
| `pw find <name\|PID>` | Apps matching a name or PID, with their processes |
| `pw sys` | CPU, memory, power, GPUs, disks, network, battery |
| `pw sensors` | Temperatures, power, clocks and fans |
| `pw connections [filter]` (also `conn`) | Open TCP/UDP connections and their process |
| `pw services [filter]` (also `svc`) | Background services |
| `pw startup [filter]` | Apps that start when you sign in |
| `pw users` | Signed-in users and what their processes use |
| `pw drivers [filter]` | Loaded drivers |
| `pw installed [filter]` | Installed apps |
| `pw end <PID\|name> [--tree] [--force]` (also `kill`) | End a process |
| `pw priority <PID> <level>` | Set priority: `low`, `below`, `normal`, `above`, `high`, `realtime` |
| `pw efficiency <PID> <on\|off>` | Turn efficiency mode on or off |
| `pw service <start\|stop\|restart> <name>` | Control a service |

## Options

| Option | Meaning |
|---|---|
| `-s, --sort <cpu\|mem\|power\|disk\|net>` | Sort order (default `cpu`; `net` needs administrator) |
| `-n, --top <N>` | Rows to show (default 20) |
| `--flat` | Every process on its own, not grouped by app |
| `-w, --watch [seconds]` | Keep refreshing (default every 1 s, 0.5–60); Ctrl+C to stop |
| `--json` | Machine-readable output |
| `--tree` | With `end`: its child processes too |
| `-f, --force` | With `end`: don't ask first |
| `-h, --help` | Help |
| `-V, --version` | The version of `pw` |

## Examples

```
pw -s mem -n 10          ten apps using the most memory
pw find code             an app and its processes
pw -w 2 -s power         live view of power per app, every 2 s
pw sys                   the whole system at a glance
pw connections 443       connections on port 443
pw end 1234 --tree       end process 1234 and the processes it started
pw priority 1234 below   lower a process's priority
```

## JSON for scripts

`--json` prints the result as JSON. With `--watch`, it prints one compact JSON object per line
(NDJSON) on every update, so you can pipe it:

```
pw -w --json | jq .
```

## Administrator

Network per app needs administrator rights, so `pw` leaves it out unless you run it from an
elevated terminal. An action refused for lack of rights (ending a system process, stopping a
service) asks for administrator permission and tries again.

## pw tui

`pw tui` is a live, full-screen view. The top shows CPU (with temperature and package power),
each core, memory, GPU, disk, network and battery. Below is the process list, and a bar at the
bottom shows the most used keys. Press `?` for every key. It needs a terminal of at least a few
dozen rows and columns, and tells you if yours is too small.

### Move

| Keys | What they do |
|---|---|
| ↑ ↓ | One row |
| PgUp PgDn | A page (with Ctrl or Shift: half a page) |
| Home End, Ctrl+↑ ↓, g G | The top / the bottom |
| f | Follow the selected process as the list re-sorts |

### Find and sort

| Keys | What they do |
|---|---|
| / | Filter by name, app, PID or command line. Enter keeps it, Esc clears, Ctrl+U empties, Backspace on an empty filter closes it |
| Esc | Clear the filter (Esc never quits) |
| s S, Tab | Sort by the next / previous column |
| < > | Sort by the column to the left / right |
| 1–9 | Sort by the Nth column on screen |
| r | Reverse the sort |

### View

| Keys | What they do |
|---|---|
| t | Group by app, or every process on its own |
| → ← | By app: open / close (← goes up). All processes: next / previous sort |
| Enter | By app: open or close; otherwise details |
| e E | Open all / close all apps |
| i | Details: command line, path, parent, user… |
| + - | Update less / more often (0.5–10 s) |
| Space | Pause or resume |

### Act

| Keys | What they do |
|---|---|
| k | End the process (asks first) |
| K | End it and the processes it started |
| p | Change its priority |
| c C | Copy its command line / its PID |
| ? | All keys |
| q, Ctrl+C | Quit |

### Mouse

- **Click** a row to select it, a column header to sort by it, or a key in the bottom bar to press
  it.
- **Double-click** opens (like Enter); clicking ▸ opens an app.
- **Right-click** a row to set its priority.
- **Wheel** scrolls. Hold Shift and drag to select text.

### Remembered between runs

The sort, the view (by app or all) and the update rate are kept for next time.

### Colour

Set the `NO_COLOR` environment variable to turn colours off.
