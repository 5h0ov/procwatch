//! "Open procwatch instead of Task Manager": the Image File Execution Options redirect that
//! Process Explorer and System Informer use. Windows starts the `Debugger` program in place of
//! taskmgr.exe, so Ctrl+Shift+Esc, the taskbar menu and Ctrl+Alt+Del all open procwatch.
use super::registry::{check, open, subkeys, text, values, wide};
use procwatch_core::actions::ActionError;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCreateKeyExW, RegDeleteKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_SET_VALUE, KEY_WOW64_64KEY, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const IFEO: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe";

/// The program Windows runs instead of Task Manager, if any (procwatch or another tool).
pub fn replacement() -> Option<String> {
    let k = open(HKEY_LOCAL_MACHINE, IFEO, KEY_READ).ok()?;
    values(&k).into_iter().find(|(n, _)| n.eq_ignore_ascii_case("Debugger")).map(|(_, d)| text(&d))
}

/// Points the redirect at this procwatch, or removes it. Needs administrator rights (HKLM).
/// Always this exe, never a path from outside: the elevated helper must not be usable to make
/// Windows run an arbitrary program.
pub fn set_replace(on: bool) -> Result<(), ActionError> {
    if !on {
        let k = match open(HKEY_LOCAL_MACHINE, IFEO, KEY_SET_VALUE) {
            // No key: already off.
            Err(ActionError::NotFound) => return Ok(()),
            k => k?,
        };
        let r = unsafe { RegDeleteValueW(k.0, PCWSTR(wide("Debugger").as_ptr())) };
        if r != ERROR_FILE_NOT_FOUND {
            check(r)?;
        }
        // The key itself too, unless something else keeps settings in it.
        let empty =
            open(HKEY_LOCAL_MACHINE, IFEO, KEY_READ).is_ok_and(|k| values(&k).is_empty() && subkeys(&k).is_empty());
        if empty {
            let _ =
                unsafe { RegDeleteKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wide(IFEO).as_ptr()), KEY_WOW64_64KEY.0, None) };
        }
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    let mut key = HKEY::default();
    check(unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(wide(IFEO).as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE | KEY_WOW64_64KEY,
            None,
            &mut key,
            None,
        )
    })?;
    let k = super::registry::Key(key);
    let data: Vec<u8> =
        format!("\"{}\"", exe.display()).encode_utf16().chain([0]).flat_map(|c| c.to_le_bytes()).collect();
    check(unsafe { RegSetValueExW(k.0, PCWSTR(wide("Debugger").as_ptr()), None, REG_SZ, Some(&data)) })
}

/// Starts Windows' own Task Manager despite the redirect. Windows skips the redirect for a
/// process started under a debugger, so it's started that way and the debugger detaches at once
/// (Process Explorer does the same).
pub fn open_real() -> Result<(), ActionError> {
    use windows::Win32::System::Diagnostics::Debug::{DebugActiveProcessStop, DebugSetProcessKillOnExit};
    use windows::Win32::System::Threading::{
        CreateProcessW, DEBUG_ONLY_THIS_PROCESS, PROCESS_INFORMATION, STARTUPINFOW,
    };
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let mut cmd = wide(&format!(r#""{dir}\System32\Taskmgr.exe""#));
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    unsafe {
        CreateProcessW(
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            None,
            None,
            false,
            DEBUG_ONLY_THIS_PROCESS,
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
        // Task Manager always runs as administrator, and only an elevated process may start one
        // under a debugger: from a normal procwatch Windows answers "elevation required", which
        // becomes AccessDenied so the caller retries through the permission prompt.
        .map_err(|e| {
            if e.code() == windows::Win32::Foundation::ERROR_ELEVATION_REQUIRED.to_hresult() {
                ActionError::AccessDenied
            } else {
                ActionError::Other(e.message())
            }
        })?;
        let _ = DebugSetProcessKillOnExit(false);
        let _ = DebugActiveProcessStop(pi.dwProcessId);
        let _ = windows::Win32::Foundation::CloseHandle(pi.hThread);
        let _ = windows::Win32::Foundation::CloseHandle(pi.hProcess);
    }
    Ok(())
}

/// Started through the redirect (`args` name taskmgr.exe): be procwatch on the taskbar. Windows
/// hands a started program its shortcut's app id, so opened from Task Manager's Start menu entry
/// procwatch got Task Manager's name and icon there. Call before any window exists.
pub fn own_identity(args: &[String]) {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    if !args.get(1).is_some_and(|a| a.to_ascii_lowercase().ends_with("taskmgr.exe")) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let id = app_id(&exe.display().to_string(), std::env::var("ProgramFiles").ok().as_deref());
    let _ = unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(id)) };
}

/// The id Windows gives a program that sets none: its path, with Program Files as a folder id. The
/// same one here, so the window shares its button with procwatch pinned to the taskbar.
fn app_id(exe: &str, program_files: Option<&str>) -> String {
    match program_files.and_then(|pf| exe.strip_prefix(pf)).filter(|rest| rest.starts_with('\\')) {
        Some(rest) => format!("{{6D809377-6AF0-444B-8957-A3773F02200E}}{rest}"),
        None => exe.to_string(),
    }
}

/// Another procwatch already open (maybe hidden in the tray): bring its window forward and say
/// so, so this copy can quit. With the redirect on, Ctrl+Shift+Esc would otherwise open a second
/// procwatch every time.
pub fn focus_existing() -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextW, GetWindowThreadProcessId};
    struct Find {
        me: u32,
        exe: String,
        found: Option<isize>,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        let f = unsafe { &mut *(l.0 as *mut Find) };
        let mut buf = [0u16; 64];
        let n = unsafe { GetWindowTextW(h, &mut buf) } as usize;
        let title = String::from_utf16_lossy(&buf[..n]);
        if title == "procwatch" || title == "procwatch (Administrator)" {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            // Same program, other process: not an Explorer folder that happens to be called procwatch.
            if pid != f.me && super::details::image_name(pid).is_some_and(|e| e.eq_ignore_ascii_case(&f.exe)) {
                f.found = Some(h.0 as isize);
                return false.into();
            }
        }
        true.into()
    }
    let exe = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    let Some(exe) = exe else { return false };
    let mut f = Find { me: std::process::id(), exe, found: None };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut Find as isize));
    }
    match f.found {
        Some(h) => {
            super::show_window(h);
            true
        }
        None => false,
    }
}
