//! Process actions: ending, showing in Explorer, switching to, priority, efficiency mode, dump
//! files, file properties and web search.
use procwatch_core::actions::{ActionError, Capabilities, Priority, ProcessControl};
use procwatch_core::model::Pid;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, HANDLE, HWND, LPARAM,
};
use windows::Win32::System::Threading::{
    GetProcessInformation, GetProcessTimes, OpenProcess, ProcessPowerThrottling, SetPriorityClass,
    SetProcessInformation, TerminateProcess, ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS,
    HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, PROCESS_ACCESS_RIGHTS, PROCESS_CREATION_FLAGS,
    PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_TERMINATE,
    PROCESS_VM_READ, REALTIME_PRIORITY_CLASS,
};

struct WinControl;

pub fn process_control() -> Box<dyn ProcessControl> {
    Box::new(WinControl)
}

fn map(e: windows::core::Error) -> ActionError {
    if e.code() == ERROR_ACCESS_DENIED.to_hresult() {
        ActionError::AccessDenied
    } else if e.code() == ERROR_INVALID_PARAMETER.to_hresult() {
        ActionError::NotFound
    } else {
        ActionError::Other(e.message())
    }
}

impl ProcessControl for WinControl {
    fn end_checked(&self, pid: Pid, expected_start: Option<u64>) -> Result<(), ActionError> {
        let h = open_checked(pid, expected_start, PROCESS_TERMINATE)?;
        let r = unsafe { TerminateProcess(h, 1) }.map_err(map);
        close(h);
        r
    }

    fn reveal(&self, path: &Path) -> Result<(), ActionError> {
        // Elevated: open the Explorer window with normal rights (see shell_open_unelevated).
        if crate::caps().elevated {
            return super::elevation::shell_open_unelevated("explorer.exe", &format!("/select,\"{}\"", path.display()));
        }
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path.as_os_str());
        std::process::Command::new("explorer.exe")
            .arg(arg)
            .spawn()
            .map(|_| ())
            .map_err(|e| ActionError::Other(e.to_string()))
    }

    fn restartable(&self, name: &str, exe: Option<&Path>) -> bool {
        super::shell::restartable(name, exe)
    }

    fn restart(&self, pid: Pid, start: Option<u64>) -> Result<(), ActionError> {
        super::shell::restart(pid, start)
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            switch_to: true,
            priority: true,
            // Efficiency mode (EcoQoS) is Windows 11's.
            efficiency_mode: super::windows_build().is_some_and(|b| b >= 22000),
            dump: true,
            properties: true,
        }
    }

    fn has_window(&self, pid: Pid) -> bool {
        main_window(pid).is_some()
    }

    fn switch_to(&self, pid: Pid) -> Result<(), ActionError> {
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE};
        let hwnd = main_window(pid).ok_or_else(|| ActionError::Other("It has no window to switch to.".into()))?;
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
        Ok(())
    }

    fn set_priority(&self, pid: Pid, start: Option<u64>, p: Priority) -> Result<(), ActionError> {
        let h = open_checked(pid, start, PROCESS_SET_INFORMATION)?;
        let r = unsafe { SetPriorityClass(h, priority_class(p)) }.map_err(map);
        close(h);
        r
    }

    fn efficiency_mode(&self, pid: Pid) -> Option<bool> {
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
        let mut s = throttling(false);
        let r =
            unsafe { GetProcessInformation(h, ProcessPowerThrottling, &mut s as *mut _ as *mut _, THROTTLING_SIZE) };
        close(h);
        r.ok()?;
        let bit = PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
        Some(s.ControlMask & bit != 0 && s.StateMask & bit != 0)
    }

    /// What Task Manager does: EcoQoS (execution-speed throttling) plus the lowest priority class;
    /// off restores both.
    fn set_efficiency_mode(&self, pid: Pid, start: Option<u64>, on: bool) -> Result<(), ActionError> {
        let h = open_checked(pid, start, PROCESS_SET_INFORMATION)?;
        let s = throttling(on);
        let r =
            unsafe { SetProcessInformation(h, ProcessPowerThrottling, &s as *const _ as *const _, THROTTLING_SIZE) }
                .and_then(|_| unsafe {
                    SetPriorityClass(h, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS })
                })
                .map_err(map);
        close(h);
        r
    }

    /// Full memory dump to `%TEMP%\<name>.DMP`, as Task Manager does (numbered if that exists).
    fn create_dump(&self, pid: Pid, start: Option<u64>, name: &str) -> Result<std::path::PathBuf, ActionError> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::System::Diagnostics::Debug::{
            MiniDumpWithFullMemory, MiniDumpWithHandleData, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules,
            MiniDumpWriteDump,
        };
        let h = open_checked(pid, start, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)?;
        let stem =
            Path::new(name).file_stem().map_or_else(|| format!("pid{pid}"), |s| s.to_string_lossy().into_owned());
        let dir = std::env::temp_dir();
        let mut path = dir.join(format!("{stem}.DMP"));
        let mut n = 1;
        while path.exists() {
            n += 1;
            path = dir.join(format!("{stem} ({n}).DMP"));
        }
        let file = match std::fs::File::create(&path) {
            Ok(f) => f,
            Err(e) => {
                close(h);
                return Err(ActionError::Other(format!("Couldn't create {}: {e}", path.display())));
            }
        };
        let kind =
            MiniDumpWithFullMemory | MiniDumpWithHandleData | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules;
        let r = unsafe { MiniDumpWriteDump(h, pid, HANDLE(file.as_raw_handle()), kind, None, None, None) };
        close(h);
        drop(file);
        match r {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(map(e))
            }
        }
    }

    fn properties(&self, path: &Path) -> Result<(), ActionError> {
        use windows::Win32::UI::Shell::{SHObjectProperties, SHOP_FILEPATH};
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let ok = unsafe { SHObjectProperties(None, SHOP_FILEPATH, PCWSTR(wide.as_ptr()), PCWSTR::null()) };
        if ok.as_bool() {
            Ok(())
        } else {
            Err(ActionError::Other("Windows couldn't show the properties.".into()))
        }
    }

    fn open_url(&self, url: &str) -> Result<(), ActionError> {
        // Elevated: never start the browser as administrator.
        if crate::caps().elevated {
            return super::elevation::shell_open_unelevated(url, "");
        }
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
        let r = unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
        };
        // Above 32 means it worked.
        if r.0 as isize > 32 {
            Ok(())
        } else {
            Err(ActionError::Other("Couldn't open the browser.".into()))
        }
    }
}

/// Opens `pid` with `access`, but only if it's still the process that started at `start`
/// (`None` skips the check): Windows reuses PIDs, and an action must never hit a different process.
pub(super) fn open_checked(pid: Pid, start: Option<u64>, access: PROCESS_ACCESS_RIGHTS) -> Result<HANDLE, ActionError> {
    let h = unsafe { OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map_err(map)?;
    if start.is_some_and(|want| creation_time(h) != Some(want)) {
        close(h);
        return Err(ActionError::NotFound);
    }
    Ok(h)
}

fn close(h: HANDLE) {
    unsafe {
        let _ = CloseHandle(h);
    }
}

fn priority_class(p: Priority) -> PROCESS_CREATION_FLAGS {
    match p {
        Priority::Low => IDLE_PRIORITY_CLASS,
        Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        Priority::Normal => NORMAL_PRIORITY_CLASS,
        Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        Priority::High => HIGH_PRIORITY_CLASS,
        Priority::Realtime => REALTIME_PRIORITY_CLASS,
    }
}

const THROTTLING_SIZE: u32 = std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32;

fn throttling(on: bool) -> PROCESS_POWER_THROTTLING_STATE {
    PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    }
}

/// The process's main window: visible, top-level and not owned by another window (what the
/// taskbar shows).
fn main_window(pid: Pid) -> Option<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };
    struct Search {
        pid: Pid,
        found: Option<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> BOOL {
        let s = unsafe { &mut *(l.0 as *mut Search) };
        let mut owner_pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner_pid)) };
        let owned = unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok_and(|o| !o.is_invalid());
        if owner_pid == s.pid && unsafe { IsWindowVisible(hwnd) }.as_bool() && !owned {
            s.found = Some(hwnd);
            return false.into(); // found: stop
        }
        true.into()
    }
    let mut s = Search { pid, found: None };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut s as *mut Search as isize));
    }
    s.found
}

/// Process creation time as the same Unix-ms value the process list reports as `start_time`
/// (both round the same FILETIME down, so the same process always matches exactly).
fn creation_time(h: HANDLE) -> Option<u64> {
    let (mut c, mut e, mut k, mut u) =
        (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.ok()?;
    Some(super::filetime_to_unix_ms(((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64))
}
