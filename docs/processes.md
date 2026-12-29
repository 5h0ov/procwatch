# The process list

![The process list grouped by app, with one app expanded](images/processes.png)

The process list sits on **Overview**, below the cards. It shows every running process with what
it uses right now.

## By app or Flat

- **By app** groups processes under the app they belong to. Click the arrow beside an app (or
  press →) to see its processes; a process that started others opens the same way.
- **Flat** shows every process on its own row.

Right-click a row with children and choose **Expand all** or **Collapse all** to open or close
everything under it (Shift+→ / Shift+← do the same).

## Names, icons and labels

Each row shows the program's icon. Helper processes that would otherwise all look the same get a
short label from their command line, for example `node.exe · Next.js dev` or
`Code.exe · TypeScript server`.

## Search

Type in **Search name, PID or command line** (or press Ctrl+F or `/`). Matches are found in
process names, PIDs and full command lines. Esc clears the search.

## Sorting

Click a column header to sort by it; click again to reverse. Sorting by name or PID starts
A→Z / lowest first; the number columns start with the largest.

### Order held while the pointer is over the list

While your pointer is over the list, rows keep their order even as numbers change, so the row you
are about to click doesn't move. The list header says **Order held while pointer is over the
list**. Move the pointer away and it re-sorts.

### Pause

**Pause** freezes the list so you can read it. The header says **Paused**. Click **Resume** to
continue.

## Columns

Right-click any column header to choose which columns to show.

Columns include Name, PID, Memory, CPU, Power (Est.), Disk, Network, GPU, GPU memory, GPU engine,
Commit, Threads, Handles, Command line, Status, User, Description, CPU time, Working set, Peak
working set, Paged pool, Non-paged pool, Page faults, Disk read, Disk write, I/O reads, I/O writes,
Priority, Session, Architecture, Elevated, Started and Image path.

- **Reorder:** drag a header sideways and drop it where the line shows.
- **Resize:** drag the divider between two headers.
- **Totals:** the main headers show the whole system's figure (for example total CPU and memory
  in use), so you can compare one app against everything.

Your choice, order and widths are saved. **Settings → Reset layout** puts them back.

## Tooltips and Details

Hover a process name for a quick look: its program and the arguments it was started with, one per
line.

Right-click a row and choose **Details** for the full command line, with a **Copy command line**
button.

## Right-click actions

What appears depends on the process and your system:

- **Switch to**: bring its window to the front.
- **End task** (Delete): end it. procwatch asks first if **Ask before ending a task** is on in
  Settings; the system's own core processes always ask.
- **End process tree**: end it and every process it started.
- **Restart**: shown for the Windows desktop shell (Explorer). Closes it and makes sure it comes
  back.
- **Efficiency mode**: on or off.
- **Set priority**: Low, Below normal, Normal, Above normal, High or Realtime.
- **Create dump file**.
- **Open file location**: opens the program's folder in Explorer.
- **Search online**: looks up the program's name in your browser.
- **Properties**: Windows' file properties for the program.
- **Copy**: name, PID, path or command line. Ctrl+C copies the selected row's name.

Actions that need administrator rights ask for permission and try again.

## GPU

The **GPU** column shows which GPU an app is using and how much, for example `GPU 1  6.3%`.
**GPU memory** and **GPU engine** are available as extra columns. GPU memory is a graphics card's own
memory, plus the main memory used by integrated graphics.

## Power (Est.)

Windows doesn't measure power per app, so this column is an estimate, in watts:

- CPU: the processor's power sensor, split by each app's share of CPU cycles.
- GPU: the graphics card's power, split by each app's share of GPU time, when the GPU reports it.
- The screen, disk, network and the rest of the PC aren't counted.

Hover the header for the same explanation. The [Power](tools.md#power) page shows the totals.

## Network

The **Network** column shows the data each app sends and receives (hover a value for upload and
download separately). It counts TCP and UDP traffic from Windows' own network events, the same
source Task Manager uses, and adds each event at the time it happened. That keeps the rates steady
and exact, but they appear about a second and a half late.

It needs administrator rights: reading those events means watching every process's network
activity system-wide, and Windows only allows that for administrators. Without them, the column is
listed as **Network (needs administrator)** with a button to restart as administrator. See
[accuracy.md](accuracy.md#network-per-process) for how it's measured.
