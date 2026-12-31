//! OS-specific implementations of procwatch-core traits.
//! Only Windows is implemented; other OSes compile to stubs that report "not supported yet".
use procwatch_core::source::{PowerSource, ProcessSource, SystemSource};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
use unsupported as os;

/// Snap layouts on the drawn maximise button (Windows 11; nothing elsewhere).
pub use os::snap;

pub fn process_source() -> Box<dyn ProcessSource> {
    os::process_source()
}
pub fn system_source() -> Box<dyn SystemSource> {
    os::system_source()
}
pub fn power_source() -> Box<dyn PowerSource> {
    os::power_source()
}

/// Installed RAM and the memory sticks (type, speed, slots). Read once: it can't change until a reboot.
pub fn memory_hardware() -> &'static procwatch_core::hardware::MemoryHardware {
    static MEM: std::sync::OnceLock<procwatch_core::hardware::MemoryHardware> = std::sync::OnceLock::new();
    MEM.get_or_init(os::memory_hardware)
}

/// The OS's UI font file, if one can be found. The app falls back to egui's built-in font.
pub fn system_ui_font() -> Option<Vec<u8>> {
    os::system_ui_font()
}

pub fn process_control() -> Box<dyn procwatch_core::actions::ProcessControl> {
    os::process_control()
}

/// Background services: Windows services (systemd units and launchd jobs to come).
pub fn service_manager() -> Box<dyn procwatch_core::services::ServiceManager> {
    os::service_manager()
}

/// Test helpers (Windows only).
#[cfg(windows)]
#[doc(hidden)]
pub use windows::test_support;

/// Sets `opts` to bypass the OS's file cache where it can (the disk benchmark measures the disk,
/// not RAM). Windows: write-through + unbuffered for writing, unbuffered for reading.
pub fn uncached_io(opts: &mut std::fs::OpenOptions, access: procwatch_core::bench::Access) {
    os::uncached_io(opts, access)
}

/// Usable area (excluding taskbars/docks) of the screen that `at` is on, or of the primary one when
/// it's on none (that screen was unplugged). All in physical pixels: [x, y, w, h].
pub fn work_area(at: [f32; 2]) -> Option<[f32; 4]> {
    os::work_area(at)
}

/// Devices and sensors. Setting up the readers can take over a second (vendor libraries, driver
/// services), so it happens on its own thread; until it's done, samples are empty and the process
/// list isn't held up.
pub fn hardware_source() -> Box<dyn procwatch_core::source::HardwareSource> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("procwatch-hw-init".into())
        .spawn(move || {
            let _ = tx.send(os::hardware_source());
        })
        .expect("spawn hardware init thread");
    Box::new(LazyHardware { rx, inner: None })
}

struct LazyHardware {
    rx: std::sync::mpsc::Receiver<Box<dyn procwatch_core::source::HardwareSource>>,
    inner: Option<Box<dyn procwatch_core::source::HardwareSource>>,
}

impl procwatch_core::source::HardwareSource for LazyHardware {
    fn sample(&mut self) -> procwatch_core::hardware::HardwareSample {
        if self.inner.is_none() {
            self.inner = self.rx.try_recv().ok();
        }
        self.inner.as_mut().map(|h| h.sample()).unwrap_or_default()
    }
}

static WANT_VENDOR_EXTRAS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell the hardware readers whether a page showing vendor extras (GPU power, clocks, fan) is open.
/// Those libraries are large (NVML ~20 MB), so they load while needed and unload a minute after. A
/// graphics card in use is read even without this, so its power is counted.
pub fn want_vendor_extras(on: bool) {
    WANT_VENDOR_EXTRAS.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn vendor_extras_wanted() -> bool {
    WANT_VENDOR_EXTRAS.load(std::sync::atomic::Ordering::Relaxed)
}

static WANT_FANS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tell the hardware readers whether a page showing fan speeds is open (they're read only then).
pub fn want_fans(on: bool) {
    WANT_FANS.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn fans_wanted() -> bool {
    WANT_FANS.load(std::sync::atomic::Ordering::Relaxed)
}

static WATCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Tell the hardware readers whether the window is on screen. While it isn't (minimised or in the
/// tray), readings only a page shows (temperatures, battery driver, drive facts) are taken less
/// often; what background bookkeeping uses (power, per-process GPU use) is read as usual.
pub fn set_watched(on: bool) {
    WATCHED.store(on, std::sync::atomic::Ordering::Relaxed);
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn watched() -> bool {
    WATCHED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Blur behind the window, untinted, in the true colours of what's there (where `caps().plain_blur`
/// or `acrylic`), and dark title bar. `hwnd` is the native window handle.
/// A no-op where the OS has no such effect.
pub fn set_backdrop(hwnd: isize, blur: bool, dark: bool) {
    os::set_backdrop(hwnd, blur, dark)
}

/// What this system can do, and facts that can't change while procwatch runs. The app, CLI and
/// core ask this instead of checking the OS at compile time, so another OS only fills in its own.
#[derive(Clone, Debug)]
pub struct Caps {
    /// Running with administrator (root) rights.
    pub elevated: bool,
    /// Network bytes per process (`ProcessRow::net_bps`). Windows: kernel network tracing, which
    /// only administrators may start.
    pub process_network: bool,
    /// The OS has a permission prompt to run one action elevated (Windows: UAC).
    pub can_elevate: bool,
    /// procwatch draws its own title bar and resize edges (the OS's frame is turned off).
    pub custom_title_bar: bool,
    /// procwatch can start when the user signs in (`set_autostart`).
    pub autostart: bool,
    /// There is a tray / notification area to put an icon in (`tray::show`).
    pub tray: bool,
    /// The OS has a plain blur of its own (Windows 10 and early Windows 11 builds).
    pub plain_blur: bool,
    /// Blur strong enough for Acrylic and the glass backgrounds works.
    pub acrylic: bool,
    /// The system's task manager can be redirected to procwatch (`taskmgr`).
    pub taskmgr_redirect: bool,
    /// The OS's name as people say it ("start with Windows").
    pub os_name: &'static str,
    /// Readers behind the Tools pages; a page whose reader isn't implemented here is hidden.
    /// `service_manager`
    pub services: bool,
    /// `startup_manager`
    pub startup_apps: bool,
    /// `user_sessions`
    pub users: bool,
    /// `connection_source`
    pub connections: bool,
    /// `installed_source`
    pub installed_apps: bool,
    /// `drivers`
    pub drivers: bool,
}

/// This system's capabilities, worked out once: pages ask every frame.
pub fn caps() -> &'static Caps {
    static CAPS: std::sync::OnceLock<Caps> = std::sync::OnceLock::new();
    CAPS.get_or_init(os::caps)
}

/// Stops per-process network tracing, if it was started (the process reader starts it when
/// `caps().process_network`). Call at exit: the OS keeps such a trace running after the process
/// that started it is gone.
pub fn stop_network_usage() {
    os::stop_network_usage()
}

/// Diagnostics for `examples/net_check`: (event id, bytes, events) the network trace has counted.
#[doc(hidden)]
pub fn network_events_by_id() -> Vec<(u16, u64, u64)> {
    os::network_events_by_id()
}

/// Diagnostics: every PID the network trace has seen, (sent, received) bytes, matched or not.
#[doc(hidden)]
pub fn network_raw_totals() -> std::collections::HashMap<u32, (u64, u64)> {
    os::network_raw_totals()
}

/// Runs `procwatch <args>` with administrator rights after the OS's permission prompt, waits, and
/// returns its exit code. `ActionError::Cancelled` when the user declines.
pub fn run_elevated(args: &[&str]) -> Result<u32, procwatch_core::actions::ActionError> {
    os::run_elevated(args)
}

/// Starts procwatch again with administrator rights (the caller then closes this one).
pub fn relaunch_elevated(args: &[&str]) -> Result<(), procwatch_core::actions::ActionError> {
    os::relaunch_elevated(args)
}

/// Waits up to `timeout` for process `pid` to exit.
pub fn wait_for_exit(pid: u32, timeout: std::time::Duration) {
    os::wait_for_exit(pid, timeout)
}

/// Test helper: opens `file` with `args` through the desktop shell, with normal rights.
#[cfg(windows)]
pub fn shell_open_unelevated(file: &str, args: &str) -> Result<(), procwatch_core::actions::ActionError> {
    os::shell_open_unelevated(file, args)
}

/// Apps that start with the OS (Windows Run keys and Startup folders for now).
pub fn startup_manager() -> Box<dyn procwatch_core::startup::StartupManager> {
    os::startup_manager()
}

/// Signed-in users and their session ids.
pub fn user_sessions() -> Vec<procwatch_core::users::UserSession> {
    os::user_sessions()
}

/// Network connections with their owning process.
pub fn connection_source() -> Box<dyn procwatch_core::connections::ConnectionSource> {
    os::connection_source()
}

/// Installed apps and their uninstallers.
pub fn installed_source() -> Box<dyn procwatch_core::installed::InstalledSource> {
    os::installed_source()
}

/// Loaded drivers / kernel modules.
pub fn drivers() -> Vec<procwatch_core::drivers::Driver> {
    os::drivers()
}

/// Whether a driver file is signed (`None` when it can't be told). Slow-ish: call off the UI thread.
pub fn driver_signed(path: &std::path::Path) -> Option<bool> {
    os::driver_signed(path)
}

#[cfg(windows)]
pub use os::Volume;

/// A drive or mount point with its size and free space.
#[cfg(not(windows))]
#[derive(Clone)]
pub struct Volume {
    pub root: std::path::PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

/// Drives / mount points to offer for scanning.
pub fn volumes() -> Vec<Volume> {
    os::volumes()
}

/// How the Disk space scan lists folders here (Windows: with the space files really take, online-only
/// files told apart, and hard links recognised; other systems: names and sizes only for now).
pub fn disk_source() -> procwatch_core::diskscan::Source {
    os::disk_source()
}

/// Moves a file or folder to the Recycle Bin / Trash. Ask the user first.
pub fn recycle(path: &std::path::Path) -> Result<(), procwatch_core::actions::ActionError> {
    os::recycle(path)
}

/// The OS's folder picker; `None` when cancelled. Blocks: call off the UI thread.
pub fn pick_folder() -> Option<std::path::PathBuf> {
    os::pick_folder()
}

/// Puts `text` on the system clipboard (for the terminal, which has no clipboard of its own).
pub fn copy_text(text: &str) -> Result<(), procwatch_core::actions::ActionError> {
    os::copy_text(text)
}

/// Today's date in local time, "YYYY-MM-DD".
pub fn local_date() -> String {
    os::local_date()
}

/// Retries an action refused with "access denied" through the OS's permission prompt: an elevated
/// copy of this program (`--elevated <action>`, see `perform_elevated`) does that one action.
/// Blocks while the prompt is up. Already elevated, or no prompt on this system: the refusal stands.
pub fn or_elevate(
    r: Result<(), procwatch_core::actions::ActionError>,
    action: procwatch_core::elevated::ElevatedAction,
) -> Result<(), procwatch_core::actions::ActionError> {
    use procwatch_core::actions::ActionError;
    match r {
        Err(ActionError::AccessDenied) if !caps().elevated => {
            let args = action.to_args();
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            match run_elevated(&refs) {
                Ok(code) => procwatch_core::elevated::from_exit_code(code),
                Err(ActionError::Unsupported) => Err(ActionError::AccessDenied),
                Err(e) => Err(e),
            }
        }
        other => other,
    }
}

/// The elevated helper's side of `or_elevate`: carries out the action in `args` (the words after
/// `--elevated`) and returns the exit code to report. Both procwatch and pw handle `--elevated`
/// with this, since `run_elevated` starts whichever of them asked.
pub fn perform_elevated(args: &[String]) -> i32 {
    use procwatch_core::elevated::ElevatedAction;
    let r = match ElevatedAction::parse(args) {
        Some(ElevatedAction::ReplaceTaskManager(on)) => taskmgr::set_replace(on),
        Some(ElevatedAction::OpenTaskManager) => taskmgr::open_real(),
        Some(a) => a.perform(&*process_control(), &*service_manager(), &*startup_manager(), &*connection_source()),
        None => Err(procwatch_core::actions::ActionError::Other("Unknown action.".into())),
    };
    procwatch_core::elevated::exit_code(&r)
}

/// The terminal for `pw tui`: raw keys, the alternate screen and the window's size.
pub mod terminal {
    use std::time::Duration;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Key {
        Up,
        Down,
        Left,
        Right,
        PageUp,
        PageDown,
        Home,
        End,
        Tab,
        BackTab,
        Enter,
        Esc,
        Backspace,
        Delete,
        CtrlC,
        CtrlUp,
        CtrlDown,
        /// Ctrl or Shift with PgUp / PgDn.
        HalfPageUp,
        HalfPageDown,
        /// Ctrl with a letter (lower case), other than Ctrl+C.
        Ctrl(char),
        Char(char),
        Resize,
        /// A click or wheel turn; moves and releases aren't reported (nothing to redraw).
        Mouse(Mouse),
    }

    /// Where (column and row of the visible window, from 0) and what the mouse did.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Mouse {
        pub x: u16,
        pub y: u16,
        pub kind: MouseKind,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MouseKind {
        Left,
        /// The second press of a left double-click (the first arrives as `Left`).
        Double,
        Right,
        WheelUp,
        WheelDown,
    }

    /// Raw keys and the alternate screen while it lives; dropping it puts the terminal back as it
    /// was. Fails when input or output isn't an interactive terminal.
    pub struct Guard(#[allow(dead_code)] crate::os::terminal::Guard);

    impl Guard {
        pub fn enter() -> anyhow::Result<Self> {
            crate::os::terminal::Guard::enter().map(Self)
        }
    }

    /// Leaves the alternate screen and shows the cursor, for a panic message to be readable
    /// before the `Guard` is dropped during unwinding (which also restores the input mode).
    pub fn leave_screen() {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = out.write_all(crate::os::terminal::LEAVE);
        let _ = out.flush();
    }

    /// Columns and rows of the visible window.
    pub fn size() -> (u16, u16) {
        crate::os::terminal::size()
    }

    /// Waits up to `timeout` for a key press or resize; `None` when the time is up.
    pub fn poll_key(timeout: Duration) -> Option<Key> {
        crate::os::terminal::poll_key(timeout)
    }
}

/// Internet speed test (Windows: WinHTTP; other systems: not yet). `None` when the system can't.
pub mod speedtest {
    use procwatch_core::actions::ActionError;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    /// The server tested against, named on the page.
    pub fn host() -> Option<&'static str> {
        #[cfg(windows)]
        return Some(crate::os::speedtest::HOST);
        #[cfg(not(windows))]
        None
    }

    /// What `progress` counts up to.
    pub const PROGRESS_FULL: u64 = 1000;

    /// Bits per second downloading for a few seconds, at most `limit` bytes; `Ok(None)` when cancelled.
    pub fn download(limit: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
        #[cfg(windows)]
        return crate::os::speedtest::download(limit, cancel, progress);
        #[cfg(not(windows))]
        {
            let _ = (limit, cancel, progress);
            Err(ActionError::Unsupported)
        }
    }

    /// Bits per second uploading, as `download`.
    pub fn upload(limit: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
        #[cfg(windows)]
        return crate::os::speedtest::upload(limit, cancel, progress);
        #[cfg(not(windows))]
        {
            let _ = (limit, cancel, progress);
            Err(ActionError::Unsupported)
        }
    }
}

/// Updating procwatch: fetching files over HTTPS, checking them, and starting the installer.
/// Elsewhere, `Unsupported` (the app then only points at the release page).
pub mod update {
    use procwatch_core::actions::ActionError;
    use std::sync::atomic::AtomicU64;

    /// How this copy of procwatch was installed, which decides how it can update.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum Install {
        /// By the installer: an update runs the new installer. `all_users`: installed for everyone
        /// (the update asks for administrator permission).
        Installer { all_users: bool },
        /// Unpacked from the zip (or built from source): updating is a manual download.
        Portable,
    }

    /// GETs an `https://` URL (at most `max` bytes); `progress` counts bytes received.
    pub fn get(url: &str, max: u64, progress: &AtomicU64) -> Result<Vec<u8>, ActionError> {
        #[cfg(windows)]
        return crate::os::http::get(url, max, progress);
        #[cfg(not(windows))]
        {
            let _ = (url, max, progress);
            Err(ActionError::Unsupported)
        }
    }

    pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
        #[cfg(windows)]
        return crate::os::http::sha256(data);
        #[cfg(not(windows))]
        {
            let _ = data;
            None
        }
    }

    pub fn install() -> Install {
        // Debug builds can act installed, to try the download in place (the final "Restart to
        // update" then really runs the installer).
        #[cfg(debug_assertions)]
        if std::env::var_os("PROCWATCH_PRETEND_INSTALLED").is_some() {
            return Install::Installer { all_users: false };
        }
        #[cfg(windows)]
        {
            let Ok(exe) = std::env::current_exe() else { return Install::Portable };
            let Some(dir) = exe.parent() else { return Install::Portable };
            // The installer leaves its uninstaller beside the exe; the zip has none.
            if !dir.join("unins000.exe").is_file() {
                return Install::Portable;
            }
            let under = |var: &str| {
                std::env::var_os(var).is_some_and(|pf| {
                    dir.to_string_lossy().to_lowercase().starts_with(&pf.to_string_lossy().to_lowercase())
                })
            };
            Install::Installer { all_users: under("ProgramFiles") || under("ProgramFiles(x86)") }
        }
        #[cfg(not(windows))]
        Install::Portable
    }

    /// Starts a downloaded installer silently, with normal rights (it asks for administrator
    /// permission itself for an all-users install). It asks the running procwatch to quit, replaces
    /// the files and starts the new version.
    pub fn run_installer(path: &std::path::Path, all_users: bool) -> Result<(), ActionError> {
        #[cfg(windows)]
        {
            let scope = if all_users { "/ALLUSERS" } else { "/CURRENTUSER" };
            let args = format!("/SILENT /SUPPRESSMSGBOXES /NORESTART {scope}");
            crate::os::shell_open_unelevated(&path.to_string_lossy(), &args)
        }
        #[cfg(not(windows))]
        {
            let _ = (path, all_users);
            Err(ActionError::Unsupported)
        }
    }
}

/// Now in local time, "YYYY-MM-DD HH:MM".
pub fn local_datetime() -> String {
    os::local_datetime()
}

/// The icon of a program, or of an icon location (`InstalledApp::icon`: a file, on Windows with
/// `,number` when it holds several): width, height and RGBA pixels. `None` without one (or on other systems,
/// for now).
pub fn exe_icon(path: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
    os::exe_icon(path)
}

/// Opening procwatch in place of the system's task manager (Windows: Ctrl+Shift+Esc and friends).
pub mod taskmgr {
    use procwatch_core::actions::ActionError;

    /// The program that opens instead of the task manager, if any.
    pub fn replacement() -> Option<String> {
        crate::os::taskmgr::replacement()
    }
    /// Turn the redirect to this procwatch on or off (needs administrator rights).
    pub fn set_replace(on: bool) -> Result<(), ActionError> {
        crate::os::taskmgr::set_replace(on)
    }
    /// Open the system's own task manager even while the redirect is on.
    pub fn open_real() -> Result<(), ActionError> {
        crate::os::taskmgr::open_real()
    }
    /// Opened in the task manager's place: show as procwatch on the taskbar, not as it. `args` are
    /// the program's own; call before any window exists.
    pub fn own_identity(args: &[String]) {
        crate::os::taskmgr::own_identity(args)
    }
    /// Bring an already-open procwatch forward; `true` means this copy should quit.
    pub fn focus_existing() -> bool {
        crate::os::taskmgr::focus_existing()
    }
}

/// "Please quit" between procwatch processes: how the installer closes a running copy (even an
/// elevated one) so it saves its settings and exits normally, instead of being killed.
pub mod quit {
    /// Calls `on_quit` (on another thread) when another process asks this procwatch to quit.
    pub fn listen(on_quit: Box<dyn Fn() + Send>) {
        crate::os::quit::listen(on_quit)
    }
    /// Asks a running procwatch to quit; true if one was there to ask.
    pub fn request() -> bool {
        crate::os::quit::request()
    }
}

/// Start procwatch when the user signs in (optionally minimised), or stop doing so.
pub fn set_autostart(on: bool, minimized: bool) -> Result<(), procwatch_core::actions::ActionError> {
    os::set_autostart(on, minimized)
}

/// The tray / notification-area icon (Windows for now).
pub mod tray {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TrayEvent {
        Open,
        Exit,
    }

    /// Keeps the icon shown; dropping it removes the icon.
    pub struct Tray {
        #[cfg(windows)]
        _inner: crate::os::tray::Tray,
    }

    /// Sets the text shown when hovering the icon (no-op when there is none).
    pub fn set_tip(text: &str) {
        #[cfg(windows)]
        crate::os::tray::set_tip(text);
        #[cfg(not(windows))]
        let _ = text;
    }

    /// Shows the icon; `on_event` runs on the tray's own thread.
    pub fn show(on_event: impl Fn(TrayEvent) + Send + 'static) -> Option<Tray> {
        #[cfg(windows)]
        {
            use crate::os::tray as t;
            let inner = t::show(Box::new(move |e| {
                on_event(match e {
                    t::TrayEvent::Open => TrayEvent::Open,
                    t::TrayEvent::Exit => TrayEvent::Exit,
                })
            }));
            Some(Tray { _inner: inner })
        }
        #[cfg(not(windows))]
        {
            let _ = on_event;
            None
        }
    }
}

/// Shows a hidden or minimised window and brings it to the front.
pub fn show_window(hwnd: isize) {
    os::show_window(hwnd)
}

/// Gives the window the app icon (Windows; elsewhere the desktop file does this).
pub fn use_app_icon(hwnd: isize) {
    os::use_app_icon(hwnd)
}

/// Lets the terminal understand escape codes (clearing the screen for `pw --watch`). Other systems'
/// terminals always do.
pub fn enable_terminal_colors() {
    os::enable_terminal_colors()
}

/// False while the window is minimised or hidden (in the tray): nothing on screen needs drawing.
pub fn window_showing(hwnd: isize) -> bool {
    os::window_showing(hwnd)
}

/// Asks a window to close, as its close button would.
pub fn close_window(hwnd: isize) {
    os::close_window(hwnd)
}
