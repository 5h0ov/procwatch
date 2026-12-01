//! Windows services through the Service Control Manager: list with status, startup type,
//! description and hosting process; start, stop and restart (those need administrator rights).
use procwatch_core::actions::ActionError;
use procwatch_core::services::{Service, ServiceCapabilities, ServiceManager, ServiceState, StartType};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_DEPENDENT_SERVICES_RUNNING, ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_NOT_ACTIVE,
};
use windows::Win32::System::Services::*;

/// Startup type and description change rarely; re-read them this often.
const CONFIG_EVERY: Duration = Duration::from_secs(30);

pub struct WinServices {
    config: HashMap<String, (Option<StartType>, Option<String>)>,
    config_at: Option<Instant>,
}

pub fn service_manager() -> Box<dyn ServiceManager> {
    Box::new(WinServices { config: HashMap::new(), config_at: None })
}

/// A service manager handle, closed on drop.
struct Scm(SC_HANDLE);

impl Drop for Scm {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn scm() -> Result<Scm, ActionError> {
    unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) }
        .map(Scm)
        .map_err(map)
}

fn open(scm: &Scm, name: &str, access: u32) -> Result<Scm, ActionError> {
    let wide = wide(name);
    unsafe { OpenServiceW(scm.0, PCWSTR(wide.as_ptr()), access) }.map(Scm).map_err(map)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn string(p: PWSTR) -> Option<String> {
    (!p.is_null()).then(|| unsafe { p.to_string() }.ok()).flatten().filter(|s| !s.is_empty())
}

fn map(e: windows::core::Error) -> ActionError {
    let c = e.code();
    if c == ERROR_ACCESS_DENIED.to_hresult() {
        ActionError::AccessDenied
    } else if c == ERROR_DEPENDENT_SERVICES_RUNNING.to_hresult() {
        ActionError::Other("Other running services depend on it; stop those first.".into())
    } else {
        ActionError::Other(e.message())
    }
}

fn state(s: SERVICE_STATUS_CURRENT_STATE) -> ServiceState {
    match s {
        SERVICE_RUNNING => ServiceState::Running,
        SERVICE_STOPPED => ServiceState::Stopped,
        SERVICE_PAUSED => ServiceState::Paused,
        _ => ServiceState::Changing,
    }
}

/// Startup type and description of one service; `None`s where Windows won't say.
fn config(scm: &Scm, name: &str) -> (Option<StartType>, Option<String>) {
    let Ok(s) = open(scm, name, SERVICE_QUERY_CONFIG) else { return (None, None) };
    let mut need = 0u32;
    unsafe {
        let _ = QueryServiceConfigW(s.0, None, 0, &mut need);
    }
    let mut buf = vec![0u64; (need as usize).div_ceil(8).max(1)];
    let cfg = buf.as_mut_ptr() as *mut QUERY_SERVICE_CONFIGW;
    let start = if unsafe { QueryServiceConfigW(s.0, Some(cfg), (buf.len() * 8) as u32, &mut need) }.is_ok() {
        match unsafe { (*cfg).dwStartType } {
            SERVICE_AUTO_START => Some(if delayed(&s) { StartType::AutomaticDelayed } else { StartType::Automatic }),
            SERVICE_DEMAND_START => Some(StartType::Manual),
            SERVICE_DISABLED => Some(StartType::Disabled),
            SERVICE_BOOT_START | SERVICE_SYSTEM_START => Some(StartType::System),
            _ => None,
        }
    } else {
        None
    };
    let description = config2(&s, SERVICE_CONFIG_DESCRIPTION)
        .and_then(|b| string(unsafe { (*(b.as_ptr() as *const SERVICE_DESCRIPTIONW)).lpDescription }));
    (start, description)
}

fn delayed(s: &Scm) -> bool {
    config2(s, SERVICE_CONFIG_DELAYED_AUTO_START_INFO).is_some_and(|b| {
        unsafe { (*(b.as_ptr() as *const SERVICE_DELAYED_AUTO_START_INFO)).fDelayedAutostart }.as_bool()
    })
}

/// `QueryServiceConfig2W` into an 8-byte-aligned buffer (the result holds pointers into itself).
fn config2(s: &Scm, level: SERVICE_CONFIG) -> Option<Vec<u64>> {
    let mut need = 0u32;
    unsafe {
        let _ = QueryServiceConfig2W(s.0, level, None, &mut need);
    }
    if need == 0 {
        return None;
    }
    let mut buf = vec![0u64; (need as usize).div_ceil(8)];
    let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8) };
    unsafe { QueryServiceConfig2W(s.0, level, Some(bytes), &mut need) }.ok()?;
    Some(buf)
}

fn status(s: &Scm) -> Option<SERVICE_STATUS> {
    let mut st = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(s.0, &mut st) }.ok()?;
    Some(st)
}

/// Waits until the service reaches `want` (or gives up after `limit`).
fn wait_for(s: &Scm, want: SERVICE_STATUS_CURRENT_STATE, limit: Duration) -> bool {
    let t = Instant::now();
    while t.elapsed() < limit {
        if status(s).is_some_and(|st| st.dwCurrentState == want) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

impl ServiceManager for WinServices {
    fn list(&mut self) -> Result<Vec<Service>, ActionError> {
        let scm = scm()?;
        let (mut need, mut count, mut resume) = (0u32, 0u32, 0u32);
        unsafe {
            let _ = EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                None,
                &mut need,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            );
        }
        // Services can appear between the two calls: leave room.
        let mut buf = vec![0u64; (need as usize + 4096).div_ceil(8)];
        let bytes = unsafe { std::slice::from_raw_parts_mut(buf.as_mut_ptr() as *mut u8, buf.len() * 8) };
        resume = 0;
        unsafe {
            EnumServicesStatusExW(
                scm.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(bytes),
                &mut need,
                &mut count,
                Some(&mut resume),
                PCWSTR::null(),
            )
        }
        .map_err(map)?;
        let entries =
            unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const ENUM_SERVICE_STATUS_PROCESSW, count as usize) };
        let refresh = self.config_at.is_none_or(|t| t.elapsed() >= CONFIG_EVERY);
        if refresh {
            self.config.clear();
            self.config_at = Some(Instant::now());
        }
        let mut out = Vec::with_capacity(entries.len());
        for e in entries {
            let Some(name) = string(e.lpServiceName) else { continue };
            let p = e.ServiceStatusProcess;
            let (start_type, description) =
                self.config.entry(name.clone()).or_insert_with(|| config(&scm, &name)).clone();
            out.push(Service {
                display_name: string(e.lpDisplayName).unwrap_or_else(|| name.clone()),
                description,
                state: state(p.dwCurrentState),
                start_type,
                pid: (p.dwProcessId != 0).then_some(p.dwProcessId),
                name,
            });
        }
        Ok(out)
    }

    fn capabilities(&self) -> ServiceCapabilities {
        ServiceCapabilities { control: true, open_manager: true }
    }

    fn start(&self, name: &str) -> Result<(), ActionError> {
        let scm = scm()?;
        let s = open(&scm, name, SERVICE_START | SERVICE_QUERY_STATUS)?;
        match unsafe { StartServiceW(s.0, None) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_SERVICE_ALREADY_RUNNING.to_hresult() => Ok(()),
            Err(e) => Err(map(e)),
        }
    }

    fn stop(&self, name: &str) -> Result<(), ActionError> {
        let scm = scm()?;
        let s = open(&scm, name, SERVICE_STOP | SERVICE_QUERY_STATUS)?;
        let mut st = SERVICE_STATUS::default();
        match unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) } {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERROR_SERVICE_NOT_ACTIVE.to_hresult() => Ok(()),
            Err(e) => Err(map(e)),
        }
    }

    fn restart(&self, name: &str) -> Result<(), ActionError> {
        self.stop(name)?;
        let scm = scm()?;
        let s = open(&scm, name, SERVICE_QUERY_STATUS)?;
        if !wait_for(&s, SERVICE_STOPPED, Duration::from_secs(30)) {
            return Err(ActionError::Other("It didn't stop within 30 seconds.".into()));
        }
        self.start(name)
    }

    fn open_manager(&self) -> Result<(), ActionError> {
        std::process::Command::new("mmc.exe")
            .arg("services.msc")
            .spawn()
            .map(|_| ())
            .map_err(|e| ActionError::Other(e.to_string()))
    }
}
