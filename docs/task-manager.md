# Using procwatch instead of Task Manager

## Open procwatch with Ctrl+Shift+Esc

In **Settings → Task Manager**, tick **Open procwatch instead of Task Manager**. After that,
Ctrl+Shift+Esc, Task Manager on the Ctrl+Alt+Del screen, and Task Manager on the taskbar's menu all
open procwatch. If procwatch is already running, they bring up the open window.

Changing it asks for administrator permission, because it's a system-wide setting.

- **To open the real Task Manager** while it's on, click **Open Windows Task Manager** under the
  option (asks for administrator permission).
- **To turn it off**, untick the option.
- **Uninstalling procwatch** turns it off too, if it points at that copy.

If another tool already replaces Task Manager, procwatch tells you which, and turning the option
on replaces it. If it points at procwatch in another folder, **Use this copy** points it here.

## Tray icon

With **Keep procwatch running in the tray** on, closing the window leaves procwatch in the tray.
It keeps collecting app history and energy there, using under 2% of one CPU core. Hover the tray
icon for a live summary; right-click it for **Open procwatch** and **Exit**.

## Start at sign-in

**Start procwatch when I sign in** starts it with Windows; **Start minimised** starts it in the
tray. It's listed in Startup apps as "procwatch".

## Administrator

procwatch runs fine without administrator rights. When an action needs them (stopping a service,
ending another user's process), it asks for permission for that action only.

- **Restart as administrator** (Settings → Permissions) restarts it elevated now.
- **Always start as administrator** asks for permission each time procwatch starts. Declining
  starts it normally.

### What administrator unlocks

- The [Network column](processes.md#network) and per-app network in `pw`.
- Fan speeds on laptops that only give them to administrators.
- [Health and temperature](hardware.md) of some external SSDs.
- Actions on processes and services that belong to the system or other users, without a prompt
  each time.
