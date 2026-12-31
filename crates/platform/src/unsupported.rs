//! Placeholder for operating systems that aren't implemented yet.
use procwatch_core::model::{PowerSample, ProcessSample, SystemSample};
use procwatch_core::source::{PowerSource, ProcessSource, SystemSource};

struct Unsupported;

impl ProcessSource for Unsupported {
    fn sample(&mut self) -> anyhow::Result<Vec<ProcessSample>> {
        anyhow::bail!("not supported on this OS yet")
    }
}
impl SystemSource for Unsupported {
    fn sample(&mut self) -> anyhow::Result<SystemSample> {
        anyhow::bail!("not supported on this OS yet")
    }
}
impl PowerSource for Unsupported {
    fn sample(&mut self) -> PowerSample {
        PowerSample::default()
    }
}

pub fn process_source() -> Box<dyn ProcessSource> {
    Box::new(Unsupported)
}
pub fn system_source() -> Box<dyn SystemSource> {
    Box::new(Unsupported)
}
pub fn memory_hardware() -> procwatch_core::hardware::MemoryHardware {
    Default::default()
}
pub fn power_source() -> Box<dyn PowerSource> {
    Box::new(Unsupported)
}

pub fn system_ui_font() -> Option<Vec<u8>> {
    None
}

impl procwatch_core::actions::ProcessControl for Unsupported {
    fn end_checked(&self, _: u32, _: Option<u64>) -> Result<(), procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Other("not supported on this OS yet".into()))
    }
    fn reveal(&self, _: &std::path::Path) -> Result<(), procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Other("not supported on this OS yet".into()))
    }
}

pub fn process_control() -> Box<dyn procwatch_core::actions::ProcessControl> {
    Box::new(Unsupported)
}

/// No cache-bypass flags here: the benchmark goes through the OS cache for now.
pub fn uncached_io(_opts: &mut std::fs::OpenOptions, _access: procwatch_core::bench::Access) {}

impl procwatch_core::source::HardwareSource for Unsupported {
    fn sample(&mut self) -> procwatch_core::hardware::HardwareSample {
        // Nothing to wait for: no readers here, so "not present" is the truth, not "reading".
        procwatch_core::hardware::HardwareSample { ready: true, ..Default::default() }
    }
}

pub fn hardware_source() -> Box<dyn procwatch_core::source::HardwareSource> {
    Box::new(Unsupported)
}

pub fn work_area(_at: [f32; 2]) -> Option<[f32; 4]> {
    None
}

pub fn set_backdrop(_hwnd: isize, _blur: bool, _dark: bool) {}

impl procwatch_core::services::ServiceManager for Unsupported {
    fn list(&mut self) -> Result<Vec<procwatch_core::services::Service>, procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Unsupported)
    }
}

pub fn service_manager() -> Box<dyn procwatch_core::services::ServiceManager> {
    Box::new(Unsupported)
}

pub fn caps() -> crate::Caps {
    crate::Caps {
        elevated: false,
        process_network: false,
        can_elevate: false,
        custom_title_bar: false,
        autostart: false,
        tray: false,
        plain_blur: false,
        acrylic: false,
        taskmgr_redirect: false,
        os_name: "the system",
        services: false,
        startup_apps: false,
        users: false,
        connections: false,
        installed_apps: false,
        drivers: false,
    }
}

/// No per-process network reader here, so nothing to stop.
pub fn stop_network_usage() {}

pub fn network_events_by_id() -> Vec<(u16, u64, u64)> {
    Vec::new()
}

pub fn network_raw_totals() -> std::collections::HashMap<u32, (u64, u64)> {
    Default::default()
}

pub fn run_elevated(_args: &[&str]) -> Result<u32, procwatch_core::actions::ActionError> {
    Err(procwatch_core::actions::ActionError::Unsupported)
}

pub fn relaunch_elevated(_args: &[&str]) -> Result<(), procwatch_core::actions::ActionError> {
    Err(procwatch_core::actions::ActionError::Unsupported)
}

pub fn wait_for_exit(_pid: u32, timeout: std::time::Duration) {
    std::thread::sleep(timeout.min(std::time::Duration::from_secs(2)));
}

impl procwatch_core::startup::StartupManager for Unsupported {
    fn list(&mut self) -> Result<Vec<procwatch_core::startup::StartupItem>, procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Unsupported)
    }
}

pub fn startup_manager() -> Box<dyn procwatch_core::startup::StartupManager> {
    Box::new(Unsupported)
}

pub fn user_sessions() -> Vec<procwatch_core::users::UserSession> {
    Vec::new()
}

impl procwatch_core::connections::ConnectionSource for Unsupported {
    fn list(&mut self) -> Result<Vec<procwatch_core::connections::Connection>, procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Unsupported)
    }
}

pub fn connection_source() -> Box<dyn procwatch_core::connections::ConnectionSource> {
    Box::new(Unsupported)
}

impl procwatch_core::installed::InstalledSource for Unsupported {
    fn list(&mut self) -> Result<Vec<procwatch_core::installed::InstalledApp>, procwatch_core::actions::ActionError> {
        Err(procwatch_core::actions::ActionError::Unsupported)
    }
}

pub fn installed_source() -> Box<dyn procwatch_core::installed::InstalledSource> {
    Box::new(Unsupported)
}

pub fn drivers() -> Vec<procwatch_core::drivers::Driver> {
    Vec::new()
}

pub fn driver_signed(_path: &std::path::Path) -> Option<bool> {
    None
}

pub fn volumes() -> Vec<crate::Volume> {
    Vec::new()
}

pub fn disk_source() -> procwatch_core::diskscan::Source {
    procwatch_core::diskscan::Source { list: procwatch_core::diskscan::list_std, prepare: || {} }
}

pub fn recycle(_path: &std::path::Path) -> Result<(), procwatch_core::actions::ActionError> {
    Err(procwatch_core::actions::ActionError::Unsupported)
}

pub fn pick_folder() -> Option<std::path::PathBuf> {
    None
}

pub fn copy_text(_text: &str) -> Result<(), procwatch_core::actions::ActionError> {
    Err(procwatch_core::actions::ActionError::Unsupported)
}

/// UTC until the per-OS local-time reader exists.
pub fn local_date() -> String {
    let days =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400) as i64;
    procwatch_core::apphistory::oldest_kept_from_epoch_days(days)
}

/// UTC until the per-OS local-time reader exists.
pub fn local_datetime() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    format!("{} {:02}:{:02} UTC", local_date(), s / 3600 % 24, s / 60 % 60)
}

pub fn set_autostart(_on: bool, _minimized: bool) -> Result<(), procwatch_core::actions::ActionError> {
    Err(procwatch_core::actions::ActionError::Unsupported)
}

pub fn exe_icon(_path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    None
}

/// No installer here that needs to close a running copy.
pub mod quit {
    pub fn listen(_on_quit: Box<dyn Fn() + Send>) {}
    pub fn request() -> bool {
        false
    }
}

pub mod terminal {
    use crate::terminal::Key;
    use std::time::Duration;

    pub const LEAVE: &[u8] = b"";

    pub struct Guard;

    impl Guard {
        pub fn enter() -> anyhow::Result<Self> {
            anyhow::bail!("isn't available on this system yet")
        }
    }

    // Like the real one, putting the terminal back on drop is the guard's job (nothing to undo
    // here yet), so callers' `drop(guard)` reads the same on every system.
    impl Drop for Guard {
        fn drop(&mut self) {}
    }

    pub fn size() -> (u16, u16) {
        (80, 25)
    }

    pub fn poll_key(timeout: Duration) -> Option<Key> {
        std::thread::sleep(timeout);
        None
    }
}

pub mod taskmgr {
    use procwatch_core::actions::ActionError;
    pub fn replacement() -> Option<String> {
        None
    }
    pub fn set_replace(_on: bool) -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
    pub fn open_real() -> Result<(), ActionError> {
        Err(ActionError::Unsupported)
    }
    pub fn own_identity(_args: &[String]) {}
    pub fn focus_existing() -> bool {
        false
    }
}

pub fn show_window(_hwnd: isize) {}

pub fn close_window(_hwnd: isize) {}

pub fn window_showing(_hwnd: isize) -> bool {
    true
}

pub mod snap {
    pub fn install(_hwnd: isize, _wake: Box<dyn Fn() + Send + Sync>) {}
    pub fn set_button(_r: Option<[i32; 4]>) {}
    pub fn hovered() -> bool {
        false
    }
}

pub fn use_app_icon(_hwnd: isize) {}

pub fn enable_terminal_colors() {}
