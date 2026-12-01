# Getting started

## Download

Get procwatch from [Releases](https://github.com/5h0ov/procwatch/releases). Each release has:

- **The installer** (`procwatch-<version>-setup.exe`): adds procwatch to the Start menu, can put
  `pw` on your PATH, and updates in place next time.
- **The portable zip** (`procwatch-<version>-windows-x64-portable.zip`): unzip anywhere and run
  `procwatch.exe`. Nothing is installed; `pw.exe` is in the same folder.
- **`SHA256SUMS.txt`**: checksums of the files above.

## Installer options

- **Just for you or for all users.** Installing for yourself needs no administrator rights.
  Installing for all users puts procwatch in Program Files and asks for them.
- **Folder.** You can pick where it goes.
- **Create a desktop shortcut** (off by default).
- **Add pw (procwatch in the terminal) to PATH** (on by default). Leave it ticked to type `pw` in
  any terminal; otherwise run `pw.exe` from the install folder.
- **Start procwatch when I sign in** (off by default).
- **Always start as administrator** (off by default). Shows per-app network and fan speeds, and
  asks for permission each time procwatch starts. See
  [What administrator unlocks](task-manager.md#what-administrator-unlocks).

The last two are also in **Settings**, so you can change them later.

## "Windows protected your PC"

procwatch isn't code-signed yet, so SmartScreen may warn you the first time you run the installer
or `procwatch.exe`. Choose **More info**, then **Run anyway**.

Releases are built from this repository by GitHub Actions. To check that your download is the file
that was built, compare its checksum with the line in `SHA256SUMS.txt`:

```
certutil -hashfile procwatch-<version>-setup.exe SHA256
```

## First run

procwatch opens on **Overview**: cards for CPU, memory and the other hardware, and the process
list below them. The sidebar on the left lists the hardware your PC has, then the tools, then
Settings. Pages only appear when your PC supports them.

Next:

- [The process list](processes.md)
- [Hardware pages](hardware.md)
- [Tools](tools.md)
- [Keyboard shortcuts](keyboard.md)

## Updating

Download the new installer and run it. If procwatch is open, the installer closes it, replaces the
files and offers to start it again on the last page. Your settings are kept.

With the portable zip, close procwatch and replace the files.

## Uninstalling

Uninstall from Windows' **Settings → Apps → Installed apps**. It removes the program files, the
Start menu and desktop shortcuts, `pw` from your PATH, starting at sign-in, and the Task Manager
redirect if it points at this copy (that step asks for administrator permission).

Your settings, app history and recordings stay in `%APPDATA%\procwatch`. Delete that folder if
you want them gone too.

## System requirements

- Windows 10 or 11, 64-bit (x64).
- Some readings depend on your hardware and drivers: GPU power, fan speeds, disk temperature and
  battery details appear only when the device reports them.
