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

When a new version is out, **Update available** shows in the title bar. Click it to download (the
file is checked against the release's checksums), then click **Restart to update**: procwatch
closes, updates and opens again. Your settings are kept. Nothing downloads or installs until you
click. Close procwatch without restarting to update and the download is kept for next time, unless a
newer version is out by then.

After an update, **What's new** shows in the title bar once: click it to read what changed. It's also
in **Settings → Updates**.

procwatch asks GitHub for the latest version when it starts and every 6 hours while open.
**Settings → Updates** turns that off or checks now.

Running a newer installer yourself works too, and is how to update from 0.1.3 or older. With the
portable zip, **Update available** opens the download page: close procwatch and replace the files.

## Uninstalling

Uninstall from Windows' **Settings → Apps → Installed apps**, or open **Uninstall procwatch** in the
install folder (`%LOCALAPPDATA%\Programs\procwatch`, unless you chose another). It removes the
program files, the Start menu and desktop shortcuts, `pw` from your PATH, starting at sign-in, and
the Task Manager redirect if it points at this copy (that step asks for administrator permission).

It then asks whether to delete your settings, app history and recordings too (the
`%APPDATA%\procwatch` folder). They stay unless you say yes, and a silent uninstall keeps them.

Using the portable zip? Run `procwatch.exe --uninstall` before deleting the folder: it closes
procwatch and undoes starting at sign-in and the Task Manager redirect.

## System requirements

- Windows 10 or 11, 64-bit (x64).
- Some readings depend on your hardware and drivers: GPU power, fan speeds, disk temperature and
  battery details appear only when the device reports them.
