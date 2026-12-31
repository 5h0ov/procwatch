//! Administrator rights. A running process can't raise its own rights, so actions that need them
//! run in a short-lived elevated copy of procwatch (Windows shows its usual UAC prompt), or the
//! whole app restarts elevated.
use procwatch_core::actions::ActionError;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, ImpersonateSelf, LookupPrivilegeValueW, SecurityImpersonation,
    TokenElevation, SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES,
    TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetExitCodeProcess, OpenProcessToken, OpenThreadToken, WaitForSingleObject,
    INFINITE,
};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let e = token_elevated(token);
        let _ = CloseHandle(token);
        e
    }
}

/// Whether an access token has administrator rights in effect.
pub(super) fn token_elevated(token: HANDLE) -> bool {
    unsafe {
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut e as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        ok && e.TokenIsElevated != 0
    }
}

/// Lets this thread, and only this one, list folders that shut administrators out too (System Volume
/// Information, other users' folders): the right backup programs use. Does nothing without
/// administrator rights.
pub(super) fn read_any_folder() {
    if !is_elevated() {
        return;
    }
    unsafe {
        let mut right = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        right.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        // The thread gets its own copy of the token, so the rest of procwatch keeps its normal rights.
        if LookupPrivilegeValueW(None, SE_BACKUP_NAME, &mut right.Privileges[0].Luid).is_err()
            || ImpersonateSelf(SecurityImpersonation).is_err()
        {
            return;
        }
        let mut token = HANDLE::default();
        if OpenThreadToken(GetCurrentThread(), TOKEN_ADJUST_PRIVILEGES, true, &mut token).is_ok() {
            let _ = AdjustTokenPrivileges(token, false, Some(&right), 0, None, None);
            let _ = CloseHandle(token);
        }
    }
}

/// Quotes one command-line argument the way Windows programs parse them.
fn quote(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"']) {
        return a.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// Starts this program again as administrator.
fn launch(args: &[&str], show: i32, wait: bool) -> Result<Option<u32>, ActionError> {
    let exe = std::env::current_exe().map_err(|e| ActionError::Other(e.to_string()))?;
    let params = args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ");
    run_as_admin(&exe.to_string_lossy(), &params, show, wait)
}

/// Starts another program as administrator, after Windows' permission prompt. `params` is passed on
/// as it is.
pub(super) fn start_as_admin(program: &str, params: &str) -> Result<(), ActionError> {
    run_as_admin(program, params, SW_SHOWNORMAL.0, false).map(|_| ())
}

fn run_as_admin(program: &str, params: &str, show: i32, wait: bool) -> Result<Option<u32>, ActionError> {
    let exe: Vec<u16> = program.encode_utf16().chain([0]).collect();
    let params: Vec<u16> = params.encode_utf16().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: show,
        ..Default::default()
    };
    if let Err(e) = unsafe { ShellExecuteExW(&mut info) } {
        // The user said No to the prompt.
        return Err(if e.code() == ERROR_CANCELLED.to_hresult() {
            ActionError::Cancelled
        } else {
            ActionError::Other(e.message())
        });
    }
    let h = info.hProcess;
    if !wait {
        if !h.is_invalid() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
        return Ok(None);
    }
    let mut code = 1u32;
    unsafe {
        WaitForSingleObject(h, INFINITE);
        let _ = GetExitCodeProcess(h, &mut code);
        let _ = CloseHandle(h);
    }
    Ok(Some(code))
}

/// Runs `procwatch <args>` elevated and waits for it; returns its exit code.
pub fn run_elevated(args: &[&str]) -> Result<u32, ActionError> {
    launch(args, SW_HIDE.0, true).map(|c| c.unwrap_or(1))
}

/// Starts an elevated procwatch with `args` (the caller then closes this one).
pub fn relaunch_elevated(args: &[&str]) -> Result<(), ActionError> {
    launch(args, SW_SHOWNORMAL.0, false).map(|_| ())
}

/// Waits up to `timeout` for process `pid` to exit (used by a restarted procwatch so the old one
/// has saved its settings first).
pub fn wait_for_exit(pid: u32, timeout: std::time::Duration) {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
    if let Ok(h) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        unsafe {
            WaitForSingleObject(h, timeout.as_millis() as u32);
            let _ = CloseHandle(h);
        }
    }
}

/// Opens a file, folder or web address through the desktop's own Explorer, so it runs with normal
/// rights even when procwatch is elevated. Otherwise a browser opened from an elevated app would run
/// as administrator too, and any website exploit would get the whole machine. The method Microsoft
/// documents for this (Raymond Chen, "How can I launch an unelevated process from my elevated
/// process"). Runs on its own thread because it needs a COM apartment.
pub fn shell_open_unelevated(file: &str, args: &str) -> Result<(), ActionError> {
    let (file, args) = (file.to_string(), args.to_string());
    std::thread::spawn(move || desktop_shell_execute(&file, &args))
        .join()
        .unwrap_or_else(|_| Err(ActionError::Other("The desktop shell didn't respond.".into())))
}

fn desktop_shell_execute(file: &str, args: &str) -> Result<(), ActionError> {
    use windows::core::{Interface, BSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, IServiceProvider, CLSCTX_LOCAL_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{
        IShellBrowser, IShellDispatch2, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser, ShellWindows,
        SVGIO_BACKGROUND, SWC_DESKTOP, SWFO_NEEDDISPATCH,
    };
    let other = |e: windows::core::Error| ActionError::Other(e.message());
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = (|| -> windows::core::Result<()> {
            let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let mut hwnd = 0i32;
            // The desktop window ignores the location arguments.
            let desktop = windows.FindWindowSW(
                &VARIANT::default(),
                &VARIANT::default(),
                SWC_DESKTOP,
                &mut hwnd,
                SWFO_NEEDDISPATCH,
            )?;
            let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
            let view = browser.QueryActiveShellView()?;
            let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
            let folder: IShellFolderViewDual = background.cast()?;
            let shell: IShellDispatch2 = folder.Application()?.cast()?;
            shell.ShellExecute(
                &BSTR::from(file),
                &VARIANT::from(args),
                &VARIANT::from(""),
                &VARIANT::from("open"),
                &VARIANT::default(),
            )
        })();
        CoUninitialize();
        r.map_err(other)
    }
}

#[cfg(test)]
mod tests {
    use super::quote;

    // Service and process names can contain spaces, quotes and trailing backslashes; a wrong
    // quote would make the elevated copy act on a different name.
    #[test]
    fn arguments_survive_quoting() {
        assert_eq!(quote("wuauserv"), "wuauserv");
        assert_eq!(quote("AntiCheatExpert Service"), "\"AntiCheatExpert Service\"");
        assert_eq!(quote(r#"a "b""#), r#""a \"b\"""#);
        assert_eq!(quote(r"C:\dir with space\"), r#""C:\dir with space\\""#);
        assert_eq!(quote(""), "\"\"");
    }
}
