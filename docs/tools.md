# Tools

![The Sensors page with temperatures, power and clocks](images/sensors.png)

The tools are listed in the sidebar under the hardware. A tool only appears when your system
supports it (for example, Power needs a readable power sensor). Lists on these pages can be
searched and sorted, and F5 reloads them.

## Sensors

Every temperature, power, clock and fan reading procwatch can read, grouped by where it comes
from, with the current value, the minimum and maximum since procwatch started, and a small chart.

## Power

What your PC draws now and over time (CPU package, GPUs, battery discharge on laptops), the energy
each app has used since procwatch started, and how the per-app numbers are estimated. See
[Power (Est.)](processes.md#power-est).

![The Power page](images/power.png)

## Connections

Every open TCP and UDP connection with the process behind it, like TCPView. Search by process,
address or port; tick **Connected only** to hide listening sockets. Right-click a TCP connection to
close it, where Windows allows. Addresses are never looked up online.

## Services

Every background service with its status, startup type and the process hosting it. Start, stop or
restart a service from its right-click menu (asks for administrator permission). **Open Services**
opens Windows' own Services tool.

## Startup apps

What starts when you sign in, enabled or not, with its publisher. Click the switch, or select a
row and press Space, to enable or disable it. It uses the same record as Task Manager, so the two
agree. Items for every user ask for administrator rights. Store apps are listed too.

## Users

Everyone signed in, with the CPU, memory, power and disk their processes use, and those processes.

## Installed apps

Name, publisher, version, install date and size, for desktop and Store apps (Windows doesn't report a
size for Store apps). **Uninstall** asks first, then opens the app's own uninstaller; a Store app is
removed right away, with its settings and data.

## Drivers

Every loaded driver with its description, provider, version, whether it's signed, and its file.
Signatures fill in a moment after the list appears.

## Disk space

Pick a drive (**Scan this drive**) or a folder (**Choose folder…**) to see what takes the space,
as a list and a treemap. Scanning changes nothing.

- Each drive's bar is coloured by space left, not percent: red under 10 GB free, amber under
  50 GB, otherwise neutral.
- The scan only reads folder listings: it opens no files and writes nothing, and lets other programs
  go first.
- Each drive's last scan is kept in memory (about 10 MB for a full one) until procwatch closes, never
  on disk. Click the drive to see it again, or **Rescan** to read the drive again.
- Point at a box for its full name, size and number of files. Big boxes show the folders inside them;
  click one to go straight there.
- Sizes are the space files really take on the disk. Windows often lists one stored file in several
  folders (a hard link). Each folder counts it once, so its size can be less than its subfolders added
  up, and less than Explorer's Properties shows, which counts it every time.
- For a whole drive, the page also says how much of the used space isn't shown. Point at it for the
  reasons and the age of the scan.
- Some folders can only be read as administrator: **Restart as administrator** scans again with them.
- Files that are only online (OneDrive, Phone Link) take no space here, so their size is shown
  separately.
- Click a folder (or press Enter) to open it; Backspace goes up a folder.
- Right-click, or press Delete, to move an item to the Recycle Bin (asks first).

## App history

Which apps used the most CPU, energy and disk over the last 7 days, 30 days, 90 days or year.
procwatch collects this itself while it runs, including from the tray; time it wasn't running
isn't counted. How long it's kept is set in Settings.

## Benchmark

- **CPU**: single-core and multi-core scores from a fixed 5-second workload.
- **Disk**: writes then reads a 1 GB file in a folder you choose, past the system cache, then
  deletes it.
- **Internet**: downloads, then uploads, for 5 seconds each with a public speed test, only when you
  click Run. It uses four connections and moves at most 250 MB down and 100 MB up; a slow line moves
  much less.
- **Overall**: a combined CPU and disk score.

Each test keeps a history with the date, result and a note you can add. Scores are comparable
only within the same version of procwatch; older results are marked "older scoring, not
comparable". Tests can be cancelled.

## Recorder

Records CPU, memory, power and disk use per app, every refresh, to a file: until you stop it, or
for 10 minutes, 1 hour or 8 hours. It keeps recording while procwatch is in the tray (about 5 MB an
hour).

Open a recording to replay it: see what happened, when, and which apps did it. Recordings can be
exported as CSV.
