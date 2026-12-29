mod clipboard;
pub use clipboard::copy_text;
mod details;
mod devnotify;
pub(crate) mod net_etw;
mod process;
mod system;

pub use process::process_source;
pub use system::{memory_hardware, system_source};
mod power;
pub use power::power_source;

/// Segoe UI (static, so digits are tabular and egui can render it).
pub fn system_ui_font() -> Option<Vec<u8>> {
    let dir = std::env::var_os("WINDIR").map(std::path::PathBuf::from).unwrap_or_else(|| "C:/Windows".into());
    std::fs::read(dir.join("Fonts").join("segoeui.ttf")).ok()
}

mod actions;
pub mod quit;
pub mod taskmgr;
pub use actions::process_control;
pub use connections::connection_source;
pub use drivers::{driver_signed, drivers};
pub use elevation::{relaunch_elevated, run_elevated, shell_open_unelevated, wait_for_exit};
pub use files::{pick_folder, recycle, volumes, Volume};
pub use installed::installed_source;
pub use services::service_manager;
pub use startup::{set_autostart, startup_manager};
pub use users::user_sessions;

#[doc(hidden)]
pub use process::test_support;

pub fn caps() -> crate::Caps {
    let elevated = elevation::is_elevated();
    crate::Caps {
        elevated,
        // Kernel network tracing needs administrator rights (see net_etw.rs).
        process_network: elevated,
        can_elevate: true,
        custom_title_bar: true,
        autostart: true,
        tray: true,
        plain_blur: plain_blur_supported(),
        acrylic: true,
        taskmgr_redirect: true,
        os_name: "Windows",
        services: true,
        startup_apps: true,
        users: true,
        connections: true,
        installed_apps: true,
        drivers: true,
    }
}

pub fn stop_network_usage() {
    net_etw::stop()
}

pub fn network_events_by_id() -> Vec<(u16, u64, u64)> {
    net_etw::by_event_id()
}

pub fn network_raw_totals() -> std::collections::HashMap<u32, (u64, u64)> {
    net_etw::raw_totals()
}

/// A FILETIME (100 ns since 1601-01-01) as milliseconds since the Unix epoch, the unit core keeps
/// process start times in. Rounds down, so the same FILETIME always gives the same value.
pub(crate) fn filetime_to_unix_ms(ft: u64) -> u64 {
    // Unix time starts 11,644,473,600 s after 1601.
    (ft / 10_000).saturating_sub(11_644_473_600_000)
}

pub fn uncached_io(opts: &mut std::fs::OpenOptions, access: procwatch_core::bench::Access) {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
    opts.custom_flags(match access {
        procwatch_core::bench::Access::Write => FILE_FLAG_WRITE_THROUGH | FILE_FLAG_NO_BUFFERING,
        procwatch_core::bench::Access::Read => FILE_FLAG_NO_BUFFERING,
    });
}
mod drivers;
mod files;
pub mod http;
mod installed;
mod registry;
pub mod snap;
pub mod speedtest;
mod startup;
pub mod terminal;
pub mod tray;

mod adl;
mod battery;
mod connections;
mod cpu;
mod disk;
mod elevation;
mod fans;
mod gpu;
mod gpu_power;
mod icons;
pub use icons::exe_icon;
mod hardware;
mod ipf;
mod net;
mod nvml;
mod pdh;
mod services;
mod shell;
mod thermal;
mod usb_health;
mod users;
pub use hardware::hardware_source;

/// The usable part of the primary screen (without the taskbar), in physical pixels: [x, y, w, h].
pub fn work_area() -> Option<[f32; 4]> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut r = RECT::default();
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut r as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    }
    .ok()?;
    Some([r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32])
}

/// Blur behind the window, the way TranslucentTB does it, and the title bar style (`dark`).
///
/// Uses the "accent" policy (`SetWindowCompositionAttribute`). Unlike Windows 11's official
/// Mica/Acrylic backdrops it works with a transparent OpenGL window and even with "Transparency
/// effects" turned off. It's undocumented but stable since Windows 10; if it's missing, nothing
/// happens. Plain blur only exists up to Windows 11 build 22000 (see `plain_blur_supported`).
pub fn set_backdrop(hwnd: isize, blur: Option<crate::Blur>, dark: bool) {
    use windows::core::s;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    #[repr(C)]
    struct AccentPolicy {
        state: i32,
        flags: i32,
        gradient_abgr: u32,
        animation_id: i32,
    }
    #[repr(C)]
    struct CompositionData {
        attribute: u32,
        data: *mut AccentPolicy,
        size: usize,
    }
    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_DISABLED: i32 = 0;
    const ACCENT_ENABLE_BLURBEHIND: i32 = 3;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: i32 = 4;

    // Only what changed reaches the compositor, and the (undocumented) blur call never runs until
    // blur is wanted. These calls end up in the compositor and the graphics driver; on one PC a
    // theme change, with Opaque and no blur ever turned on, was followed by a blue screen (kernel
    // heap corruption, from a driver), so procwatch sends nothing it doesn't have to.
    use std::sync::Mutex;
    static LAST: Mutex<Option<(isize, Option<crate::Blur>, bool)>> = Mutex::new(None);
    static BLUR_EVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let prev = last.filter(|l| l.0 == hwnd);
    *last = Some((hwnd, blur, dark));
    drop(last);
    let dark_changed = prev.is_none_or(|p| p.2 != dark);
    let blur_changed = prev.is_none_or(|p| p.1 != blur);
    if blur.is_some() {
        BLUR_EVER.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let blur_call = blur_changed && (blur.is_some() || BLUR_EVER.load(std::sync::atomic::Ordering::Relaxed));

    let h = HWND(hwnd as *mut _);
    let dark_i: i32 = dark.into();
    unsafe {
        if dark_changed {
            let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &dark_i as *const i32 as *const _, 4);
        }
        if !blur_call {
            return;
        }
        let Ok(user32) = GetModuleHandleA(s!("user32.dll")) else { return };
        let Some(f) = GetProcAddress(user32, s!("SetWindowCompositionAttribute")) else { return };
        let set: unsafe extern "system" fn(HWND, *mut CompositionData) -> i32 = std::mem::transmute(f);
        // With this flag Windows uses the tint, and also evens out the brightness of what's behind
        // towards it, however faint the tint is: over a dark tint, white comes out dark grey.
        const USE_TINT: i32 = 2;
        let (state, flags, [r, g, b, a]) = match blur {
            None => (ACCENT_DISABLED, USE_TINT, [0; 4]),
            Some(crate::Blur::Plain) if plain_blur_supported() => (ACCENT_ENABLE_BLURBEHIND, USE_TINT, [0; 4]),
            // Newer builds: acrylic without its tint is a plain blur.
            Some(crate::Blur::Plain) => (ACCENT_ENABLE_ACRYLICBLURBEHIND, 0, [0; 4]),
            Some(crate::Blur::Acrylic(tint)) => (ACCENT_ENABLE_ACRYLICBLURBEHIND, USE_TINT, tint),
        };
        let mut accent =
            AccentPolicy { state, flags, gradient_abgr: u32::from_le_bytes([r, g, b, a]), animation_id: 0 };
        let mut data = CompositionData {
            attribute: WCA_ACCENT_POLICY,
            data: &mut accent,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        set(h, &mut data);
    }
}

/// Whether Windows still has plain (untinted) blur behind windows: Windows 10 and Windows 11 up to
/// build 22000. Later builds draw it black, which is why TranslucentTB offers its Blur only there.
pub fn plain_blur_supported() -> bool {
    // Unknown build: don't offer an option that might draw black.
    windows_build().is_some_and(|b| b <= 22000)
}

/// Windows build number (22000 = first Windows 11), from the registry. `None` if unreadable.
pub(crate) fn windows_build() -> Option<u32> {
    use windows::core::w;
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let mut buf = [0u16; 16];
    let mut len = (buf.len() * 2) as u32;
    let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            w!("CurrentBuildNumber"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .ok()
    .ok()?;
    String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]).trim().parse().ok().filter(|b| *b > 0)
}

/// Today's date in local time, "YYYY-MM-DD".
pub fn local_date() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
}

/// Now in local time, "YYYY-MM-DD HH:MM".
pub fn local_datetime() -> String {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// Shows a window again (from the tray, while egui's own loop is idle because it's hidden).
pub fn show_window(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
    let h = HWND(hwnd as *mut _);
    unsafe {
        let _ = ShowWindow(h, SW_SHOW);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
}

/// Asks a window to close, as its close button would.
pub fn close_window(hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

pub fn window_showing(hwnd: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    let h = HWND(hwnd as *mut _);
    unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
}

/// Gives the window the exe's own icon (resource 1) for its taskbar button and Alt+Tab; without
/// this a window shows Windows' generic one even though the exe has an icon.
pub fn use_app_icon(hwnd: isize) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let Ok(module) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) else { return };
        // MAKEINTRESOURCE(1): Windows takes a resource number disguised as a pointer. Not a dangling
        // pointer; `ptr::dangling::<u16>()` (clippy's suggestion) would be 2, the wrong resource.
        #[allow(clippy::manual_dangling_ptr)]
        let id = PCWSTR(1 as *const u16);
        for (which, size) in [(ICON_BIG, GetSystemMetrics(SM_CXICON)), (ICON_SMALL, GetSystemMetrics(SM_CXSMICON))] {
            if let Ok(icon) = LoadImageW(Some(module.into()), id, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) {
                let _ = SendMessageW(
                    HWND(hwnd as *mut _),
                    WM_SETICON,
                    Some(WPARAM(which as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
    }
}

/// Turns on escape-code handling for this console (older consoles need asking).
pub fn enable_terminal_colors() {
    use windows::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, CONSOLE_MODE, ENABLE_VIRTUAL_TERMINAL_PROCESSING,
        STD_OUTPUT_HANDLE,
    };
    unsafe {
        let Ok(h) = GetStdHandle(STD_OUTPUT_HANDLE) else { return };
        let mut mode = CONSOLE_MODE::default();
        if GetConsoleMode(h, &mut mode).is_ok() {
            let _ = SetConsoleMode(h, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING);
        }
    }
}
