# Changelog

What changed in each release. Downloads are on the
[Releases page](https://github.com/5h0ov/procwatch/releases).

## Unreleased

_Nothing yet: changes since the last release are listed here until the next one._

## 0.2.4 (2026-12-31)

### Added
- Installed apps lists Store apps too, and can uninstall them.
- Startup apps lists Store apps that start when you sign in, and can turn them on or off.
- The boxes on Disk space have a tooltip with the full name, size, share and number of files, and big
  ones show the folders inside them.
- Disk space says how much of the drive's used space it couldn't see, and why.
  Restarting as administrator from there scans again with the folders it wasn't allowed to read.
- F5 reloads Connections, Users and the drives on Disk space, like the other lists.

### Changed
- Disk space scans several times faster, and lets other programs go first. A drive with 3.4 million
  files takes 10 to 15 seconds on a fast SSD.
- Disk space lists the small folders and all files of a folder (up to 2,000 of each) instead of adding
  them up in one row, and shows sizes under 1 MB in KB.
- Disk space keeps each drive's last scan while procwatch is open, and shows how old it is. Rescan
  reads the drive again.
- Disk space shows the space files really take, not their length: less for compressed files.
- Loading spinners use the theme's colour.
- The Internet benchmark uses four connections for 5 seconds each way and leaves out the slow start, so
  fast lines no longer read low. It moves up to 250 MB down and 100 MB up; a slow line moves much less.
- Lists aren't re-read while procwatch is minimised or in the tray.
- A drive that's slow to answer no longer freezes Disk space.

### Fixed
- Uninstalling an app whose uninstaller needs administrator rights (7-Zip, Steam, OBS and others) failed.
  It now asks for permission.
- Disk space counted files that are only online (OneDrive, Phone Link) as if they were on the disk.
  They're now shown separately.
- Disk space counted a file once for every name it has (hard links), though it's stored once. This could
  make the Windows folder look 10 GB larger than it is.
- A file deleted on Disk space could stay in the list.

## 0.2.3 (2026-12-31)

### Added
- Program icons in every list that names programs: Installed apps, Startup apps, Connections, Users,
  App history, Power, the Recorder and the GPU page.
- `pw --version` (or `-V`) shows the version.
- More works from the keyboard (see
  [Keyboard shortcuts](https://github.com/5h0ov/procwatch/blob/main/docs/keyboard.md)):
  - Arrow keys, Page Up/Down, Home and End scroll What's new, Settings and anything else that scrolls.
  - With nothing focused, the arrow keys go to the page's list. ↓ in a search box moves into it.
  - Rows can be selected in every table, not only on some pages.
  - A control you reach with Tab or the arrow keys is scrolled into view.

### Fixed
- Right-clicking a row in a list you hadn't clicked yet selected the first row instead.
- The arrow keys work in right-click menus opened with the mouse, and in the list again after the menu
  closes. They used to do nothing, or move the list behind the menu.
- The process list was in no particular order after sorting by Network and restarting without
  administrator, or after hiding the column it was sorted by. It now sorts by CPU until that column
  is back. The GPU page's process list and Sensors do the same when a narrow card hides a column.
- With the pointer over the process list while procwatch starts, the list no longer stays in the order
  of its first, incomplete reading.
- App history older than 30 days could still be deleted when the settings file was locked or missing,
  or when the PC's clock was wrong.
- Coming back to procwatch from the tray or another page with the pointer over the process list no
  longer keeps the old order.
- If a selected process ends and a new one gets its number (PID), the new one is no longer selected in
  its place, where Delete would have ended it.
- With two monitors, procwatch reopens on the one it was closed on.
- Changing the process list's columns without administrator no longer moves Network to the end.

## 0.2.2 (2026-12-30)

### Added
- What's new opens inside procwatch instead of your browser, and is always there in Settings →
  Updates. After an update, the title bar offers it once.
- An "Uninstall procwatch" shortcut in the install folder.

### Changed
- Transparency goes up to 100% (it stopped at 90%), so every background can be more see-through.
- Frosted glass has a softer grain, and none behind cards, so text on them is easier to read.

### Fixed
- App history older than 30 days could be deleted after Reset all settings, or when the settings file
  was damaged. Both keep it now.
- The arrows for scrolling the sidebar and other long lists no longer cover the names in them.
- Charts, the folder map in Disk space and scroll arrows no longer react to the pointer through a
  dialog or menu in front of them.
- On PCs where the CPU's own temperature can't be read, the Overview card showed another sensor's
  reading as "CPU temperature". It now says System temperature, and never shows a fan speed as one.

## 0.2.1 (2026-12-30)

### Added
- A new background, Frosted glass (Settings → Appearance): milky glass with a fine grain.
- Uninstalling asks whether to delete your settings, app history and recordings too.

### Changed
- Glass and Tinted glass let more of what's behind the window through.
- Acrylic shows what's behind the window over bright pages too, where it looked almost solid grey,
  and is tinted with your theme's own colour.
- Settings → Updates is tidier: one line says which version you have and whether a newer one is
  out, with one button for the next step.
- The first check for updates runs 5 seconds after start instead of 10.
- Shorter text in Settings, dialogs, tooltips and page descriptions.
- Themes are easier to read: secondary text stands out more, also on the row under the pointer,
  card edges are clearer, and GitHub Light's cards stand out from the page.

### Fixed
- An update you downloaded but didn't install is still there the next time procwatch starts, instead
  of downloading again. If a newer version is out by then, that one is offered instead.
- In a narrow window, the "Order held" note above the process list no longer covers the By app / Flat
  choice.
- Uninstalling leaves no empty registry entries or downloaded update behind, and removes only
  procwatch's own folder from PATH.

## 0.2.0 (2026-12-29)

### Added
- Two new backgrounds, Glass and Tinted glass (Settings → Appearance): what's behind the window
  shows through blurred, in brighter colours than Acrylic, and cards look like clear panels.
- Health, temperature, data written and powered-on time for some external SSDs, such as SanDisk
  Extreme and Samsung T7 and T9 models. It needs administrator, and the disk's page says so. Other
  USB drives say "Not reported over USB" instead of leaving the row out.

### Changed
- The window is drawn with Direct3D 11 instead of OpenGL, which takes less memory. If the graphics
  driver restarts, the window comes back by itself.
- GPU memory counts the main memory an integrated GPU works from, on its page and in the "GPU
  memory" column. It showed almost nothing before on PCs without a graphics card.
- AMD graphics cards also show their memory clock and fan speed. (AMD readings haven't been tried on
  real AMD hardware yet: please report anything that looks wrong.)

### Fixed
- See-through backgrounds such as Acrylic were black on PCs where an NVIDIA card draws the window.
- Power, clocks and fan speed were missing on PCs with two NVIDIA or two AMD GPUs, such as a Ryzen
  with built-in graphics plus a Radeon card.
- A graphics card's power counts towards apps' power and the energy totals all the time it's in
  use, not only while a GPU, Sensors or Power page is open.
- GPUs too old for Direct3D 12 are listed.
- Tables on every page fit a narrow window or card, instead of losing their last columns (a
  service's PID, a sensor's value).
- Values on the hardware pages are no longer cut off in a narrow card.
- Opened from Task Manager's Start menu entry (with "Open procwatch instead of Task Manager" on),
  procwatch shows its own icon and name on the taskbar, not Task Manager's.

## 0.1.7 (2026-12-26)

### Fixed
- procwatch and pw start on a clean Windows. They needed Microsoft's Visual C++ runtime, which
  many PCs have from other apps; without it they stopped with "VCRUNTIME140.dll was not found".

## 0.1.6 (2026-12-24)

### Added
- Select several rows like in Windows: Ctrl+click adds or removes a row, Shift+click selects a
  range, Shift+arrows extend it, Ctrl+A selects all. The right-click menu and keys then act on
  all of them: end several tasks (one question for all), set their priority or efficiency mode,
  start/stop/restart several services, enable or disable several startup apps, close several
  connections, and copy one line per row.

### Fixed
- Opening an app in the process list showed its processes in the order from when the pointer
  came over the list, not the current sort.
- Downloading an update no longer fails with "No answer from github.com" when one of GitHub's
  download servers can't be reached from your network: a connection that times out is tried
  again (it usually lands on another server), and errors say what went wrong instead of
  ending in a blank.

## 0.1.5 (2026-12-22)

### Changed
- Installing over an existing procwatch no longer shows the "Start when I sign in" and "Always
  start as administrator" boxes: procwatch's Settings already hold those, and unticked boxes
  looked like they would reset them (they never did).
- An app's row in the process list shows the whole app's numbers whether it's open or closed
  (it used to drop to its own small share when opened).

### Fixed
- Disk read and Disk write on an app's row now include all its processes; they showed only
  the first one (often 0 B/s for a game whose work happens in a helper process).

## 0.1.4 (2026-12-21)

### Added
- Updates from inside procwatch. When a new version is out, "Update available" shows in the
  title bar (and a line in the tray tip). Click it to download (the installer is checked
  against the release's checksums), then click "Restart to update": procwatch closes and opens
  again on the new version. Nothing downloads or installs until you click. It checks GitHub at
  start and every 6 hours while open; Settings → System → Updates turns that off or checks now.
  A copy from the zip opens the download page instead. Updating to 0.1.4 itself is still by
  hand (earlier versions can't update themselves); from here on, procwatch does it.
- Ctrl+Z / Ctrl+Y undo and redo column changes in the process list (shown, hidden or moved).
  With cards and columns on the same page, Ctrl+Z undoes whichever change came last.

### Changed
- The process list's column menu stays open while you tick columns; a click outside closes it.

### Fixed
- Selected text in a search box was invisible (the highlight hid it); it now shows.
- Ctrl+Z after moving a card works straight away; it used to do nothing until you clicked in
  the window again.
- A laptop's graphics card that has switched off to save power shows "Off (saving power)"
  instead of the last temperature from before it slept (77 °C long after a game had closed).
  procwatch also no longer asks NVIDIA's driver for power, clocks and fan while the card is off,
  so it doesn't wake it.
- On a laptop, the GPU page's Fan row shows the laptop's GPU fan speed (where it can be read)
  instead of a dash; with no reading at all the row is left out.

## 0.1.3 (2026-12-18)

### Added
- Selected rows and chosen options fade while procwatch isn't the active window, so it's clear
  when keys like Delete won't reach it.

### Fixed
- A network adapter that connects (Wi-Fi joining a network, a cable plugged in) gets its page at
  once, instead of up to 30 seconds later.
- The same for a disk that's plugged in (its name and details) and a GPU that comes back after a
  driver installs or updates.

## 0.1.2 (2026-12-06)

### Fixed
- An app could appear inside an unrelated app's tree (a game under a terminal) when Windows had
  reused the PID of the app's parent after that parent exited.

## 0.1.1 (2026-12-02)

### Fixed
- Fewer requests to Windows about the window's look: only when it really changes (not on every
  theme change or slider step), and never the blur call on Opaque. This was in response to a blue
  screen on one PC (see Known issues).
- Transparency stops at 90%: fully see-through was unusable.

### Known issues
- On one PC with an NVIDIA graphics card, procwatch was running when Windows crashed with a blue
  screen (`KERNEL_MODE_HEAP_CORRUPTION`, 0x13A). It happened at different times, not only when
  changing themes or transparency. The crash dump points at the NVIDIA driver (`nvlddmkm.sys`,
  version 610.88), not at procwatch, which runs without kernel code of its own. The changes above
  reduce what procwatch asks of the graphics driver, but they may not prevent it. If it happens
  to you: update the graphics driver (a clean install), turn on Memory Integrity (Windows
  Security → Device security → Core isolation), and please
  [open an issue](https://github.com/5h0ov/procwatch/issues) with the dump file from
  `C:\Windows\Minidump`.

### Changed
- Quieter builds: tidier project files, and the release build skips installing tools the build
  machine already has.

## 0.1.0 (2026-12-01)

First public release.

- **Processes:** grouped by app or flat, with program icons, readable labels
  ("node.exe · Next.js dev"), search, sortable and reorderable columns, a Details panel with the
  full command line, and Task Manager's actions (end task or tree, priority, efficiency mode,
  dump file and more).
- **Per-app numbers:** CPU, memory, disk, GPU, estimated power, and network (as administrator).
- **Hardware pages:** CPU, memory, every GPU, disk, network adapter and battery, with live charts
  on cards you can swap, move and resize.
- **Tools:** Sensors, Power, Connections, Services, Startup apps, Users, Installed apps, Drivers,
  Disk space, App history, Benchmark and Recorder.
- **Comfort:** themes, blur and transparency, tray icon, start at sign-in, and an option to open
  procwatch instead of Task Manager.
- **Keyboard:** Tab through everything, shortcuts for every list, Alt shows key badges.
- **pw in the terminal:** the same numbers, a live full-screen view (`pw tui`), and JSON output.
- **Installer:** no administrator rights needed, updates in place, clean uninstall.
