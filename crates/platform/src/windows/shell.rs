//! Restarting the desktop shell (Windows Explorer) the way Task Manager does: ask it to exit,
//! force it only if it won't, then make sure a shell comes back with the user's normal rights.
use procwatch_core::actions::ActionError;
use procwatch_core::model::Pid;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Threading::{
    TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_USER};

/// What Task Manager posts to the taskbar to make Explorer save its state and exit (the hidden
/// "Exit Explorer" item of the taskbar's Ctrl+Shift+right-click menu). Not in any header, but
/// stable since Windows 7 and what every shell-restart tool relies on.
const EXIT_EXPLORER: u32 = WM_USER + 436;

/// `%WINDIR%\explorer.exe`: the only explorer.exe that is the desktop shell. Copies elsewhere
/// (a renamed tool, malware dressed up as Explorer) are never offered a restart.
fn shell_path() -> Option<PathBuf> {
    let mut buf = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut buf)) } as usize;
    (n > 0 && n < buf.len()).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..n])).join("explorer.exe"))
}

pub fn restartable(name: &str, exe: Option<&Path>) -> bool {
    let (Some(exe), Some(shell)) = (exe, shell_path()) else { return false };
    name.eq_ignore_ascii_case("explorer.exe") && exe.as_os_str().eq_ignore_ascii_case(shell.as_os_str())
}

/// The PID owning the taskbar (`Shell_TrayWnd`), i.e. the running shell, if there is one.
fn taskbar_owner() -> Option<Pid> {
    let hwnd = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok()?;
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

pub fn restart(pid: Pid, start: Option<u64>) -> Result<(), ActionError> {
    // One handle for the whole job: it pins this exact process, so a reused PID can't be hit.
    let h = super::actions::open_checked(pid, start, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)?;
    let r = close_and_wait(h, pid);
    unsafe {
        let _ = CloseHandle(h);
    }
    r?;
    bring_back(pid)
}

fn close_and_wait(h: HANDLE, pid: Pid) -> Result<(), ActionError> {
    // The UI only offers the shell, but check again here: this is the last line before acting.
    let exe = super::details::image_path(h);
    let name = exe.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
    if !restartable(name.as_deref().unwrap_or(""), exe.as_deref()) {
        return Err(ActionError::Other("Only the Windows desktop shell can be restarted.".into()));
    }
    // Graceful first: Explorer saves its settings (taskbar layout, open folders) and exits.
    // Only post to the taskbar that belongs to this very process.
    let asked = unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.is_ok_and(|hwnd| {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        owner == pid && unsafe { PostMessageW(Some(hwnd), EXIT_EXPLORER, WPARAM(0), LPARAM(0)) }.is_ok()
    });
    if asked && unsafe { WaitForSingleObject(h, 3000) } == WAIT_OBJECT_0 {
        return Ok(());
    }
    // Didn't go (hung, or an explorer.exe without the taskbar): end it like Task Manager would.
    unsafe { TerminateProcess(h, 1) }.map_err(|e| ActionError::Other(e.message()))?;
    unsafe { WaitForSingleObject(h, 3000) };
    Ok(())
}

/// Windows usually restarts the shell by itself (the AutoRestartShell setting); start it only if
/// it didn't, so there's never a second shell (which would just open a File Explorer window).
fn bring_back(old: Pid) -> Result<(), ActionError> {
    if wait_for_taskbar(old, Duration::from_secs(2)) {
        return Ok(());
    }
    let shell = shell_path().ok_or_else(|| ActionError::Other("Couldn't find the Windows folder.".into()))?;
    if super::elevation::is_elevated() {
        start_as_desktop_user(&shell)?;
    } else {
        std::process::Command::new(&shell).spawn().map_err(|e| ActionError::Other(e.to_string()))?;
    }
    // Explorer takes a moment to draw the taskbar; report only if it never does.
    if wait_for_taskbar(old, Duration::from_secs(10)) {
        Ok(())
    } else {
        Err(ActionError::Other("Explorer was started, but the taskbar hasn't come back yet.".into()))
    }
}

fn wait_for_taskbar(old: Pid, within: Duration) -> bool {
    let until = Instant::now() + within;
    loop {
        if taskbar_owner().is_some_and(|p| p != old) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Starts the shell with the signed-in user's normal (unelevated) rights while procwatch runs as
/// administrator. An elevated Explorer would make the whole desktop, and everything opened from
/// it, run as administrator. The usual unelevated route (asking the running Explorer to start
/// it, see `shell_open_unelevated`) isn't there: Explorer is what's missing. So this borrows the
/// token of `sihost.exe` (the Shell Infrastructure Host, which Windows keeps running for the
/// signed-in user in every session) or `ctfmon.exe`, after checking it belongs to the same user
/// and session and isn't elevated. Refuses rather than start Explorer elevated.
fn start_as_desktop_user(exe: &Path) -> Result<(), ActionError> {
    use windows::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TokenPrimary, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT,
        TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{
        CreateProcessWithTokenW, CREATE_PROCESS_LOGON_FLAGS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION, STARTUPINFOW,
    };
    let source = desktop_user_token().ok_or_else(|| {
        ActionError::Other(
            "Explorer didn't come back, and procwatch couldn't start it without administrator rights. Start explorer.exe from Run (Win+R).".into(),
        )
    })?;
    let mut primary = HANDLE::default();
    let access = TOKEN_ACCESS_MASK(
        TOKEN_QUERY.0 | TOKEN_DUPLICATE.0 | TOKEN_ASSIGN_PRIMARY.0 | TOKEN_ADJUST_DEFAULT.0 | TOKEN_ADJUST_SESSIONID.0,
    );
    let dup = unsafe { DuplicateTokenEx(source, access, None, SecurityImpersonation, TokenPrimary, &mut primary) };
    unsafe {
        let _ = CloseHandle(source);
    }
    dup.map_err(|e| ActionError::Other(e.message()))?;
    let mut cmd: Vec<u16> = exe.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut pi = PROCESS_INFORMATION::default();
    let r = unsafe {
        CreateProcessWithTokenW(
            primary,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR::null(),
            Some(PWSTR(cmd.as_mut_ptr())),
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR::null(),
            &si,
            &mut pi,
        )
    };
    unsafe {
        let _ = CloseHandle(primary);
        if r.is_ok() {
            let _ = CloseHandle(pi.hProcess);
            let _ = CloseHandle(pi.hThread);
        }
    }
    r.map_err(|e| ActionError::Other(e.message()))
}

/// A token of the signed-in user, unelevated, from this session's sihost.exe or ctfmon.exe.
fn desktop_user_token() -> Option<HANDLE> {
    use windows::Win32::System::ProcessStatus::EnumProcesses;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::Threading::{GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut session = 0;
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.ok()?;
    let me = current_user_sid()?;
    let mut pids = vec![0u32; 4096];
    let mut bytes = 0;
    unsafe { EnumProcesses(pids.as_mut_ptr(), (pids.len() * 4) as u32, &mut bytes) }.ok()?;
    pids.truncate(bytes as usize / 4);
    for want in ["sihost.exe", "ctfmon.exe"] {
        for &pid in &pids {
            let mut s = 0;
            if unsafe { ProcessIdToSessionId(pid, &mut s) }.is_err() || s != session {
                continue;
            }
            let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { continue };
            let named = super::details::image_path(h)
                .and_then(|p| p.file_name().map(|n| n.eq_ignore_ascii_case(want)))
                .unwrap_or(false);
            let token = if named { usable_token(h, &me) } else { None };
            unsafe {
                let _ = CloseHandle(h);
            }
            if token.is_some() {
                return token;
            }
        }
    }
    None
}

/// The process's token if it is the same user as procwatch and not elevated.
fn usable_token(process: HANDLE, me: &[u8]) -> Option<HANDLE> {
    use windows::Win32::Security::{TOKEN_DUPLICATE, TOKEN_QUERY};
    use windows::Win32::System::Threading::OpenProcessToken;
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY | TOKEN_DUPLICATE, &mut t) }.ok()?;
    if !super::elevation::token_elevated(t) && token_user_sid(t).is_some_and(|s| s == me) {
        return Some(t);
    }
    unsafe {
        let _ = CloseHandle(t);
    }
    None
}

fn current_user_sid() -> Option<Vec<u8>> {
    use windows::Win32::Security::TOKEN_QUERY;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t) }.ok()?;
    let sid = token_user_sid(t);
    unsafe {
        let _ = CloseHandle(t);
    }
    sid
}

/// The token's user SID, as bytes so two can be compared.
fn token_user_sid(t: HANDLE) -> Option<Vec<u8>> {
    use windows::Win32::Security::{GetLengthSid, GetTokenInformation, TokenUser, TOKEN_USER};
    let mut buf = vec![0u8; 256];
    let mut len = 0;
    unsafe { GetTokenInformation(t, TokenUser, Some(buf.as_mut_ptr() as *mut _), buf.len() as u32, &mut len) }.ok()?;
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    let sid = user.User.Sid;
    let n = unsafe { GetLengthSid(sid) } as usize;
    Some(unsafe { std::slice::from_raw_parts(sid.0 as *const u8, n) }.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Restart must only be offered for the real shell: a look-alike explorer.exe elsewhere, or
    // a different program, would be killed with no shell to bring back.
    #[test]
    fn only_the_windows_shell_is_restartable() {
        let shell = shell_path().unwrap();
        let upper = PathBuf::from(shell.to_string_lossy().to_uppercase());
        assert!(restartable("explorer.exe", Some(&shell)));
        assert!(restartable("EXPLORER.EXE", Some(&upper)));
        assert!(!restartable("explorer.exe", Some(Path::new(r"C:\Users\x\Downloads\explorer.exe"))));
        assert!(!restartable("notepad.exe", Some(&shell.with_file_name("notepad.exe"))));
        assert!(!restartable("explorer.exe", None));
    }
}
