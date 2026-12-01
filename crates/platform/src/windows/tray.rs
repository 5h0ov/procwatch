//! The notification-area (tray) icon: click to open procwatch, right-click for Open / Exit. Runs
//! on its own thread with a hidden message-only window; dropping the handle removes the icon.
use std::sync::{Mutex, OnceLock};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    Exit,
}

type Handler = Box<dyn Fn(TrayEvent) + Send>;

/// One tray icon per process: the window procedure finds its handler here.
static HANDLER: OnceLock<Mutex<Option<Handler>>> = OnceLock::new();

/// The tray window while the icon is shown (0 otherwise), for `set_tip`.
static ICON_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

const CALLBACK: u32 = WM_APP + 1;
const CMD_OPEN: usize = 1;
const CMD_EXIT: usize = 2;

pub struct Tray {
    /// The hidden window, as an integer so the handle can cross threads.
    hwnd: std::sync::Arc<std::sync::atomic::AtomicIsize>,
}

impl Drop for Tray {
    fn drop(&mut self) {
        let h = self.hwnd.load(std::sync::atomic::Ordering::Acquire);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn notify_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    write_tip(&mut d, "procwatch");
    d
}

/// The hover text, cut to fit (Windows allows 127 characters).
fn write_tip(d: &mut NOTIFYICONDATAW, text: &str) {
    let tip: Vec<u16> = text.encode_utf16().take(d.szTip.len() - 1).collect();
    d.szTip = [0; 128];
    d.szTip[..tip.len()].copy_from_slice(&tip);
}

/// Changes the text shown when hovering the icon. Does nothing while no icon is shown.
pub fn set_tip(text: &str) {
    let h = ICON_HWND.load(std::sync::atomic::Ordering::Acquire);
    if h == 0 {
        return;
    }
    let mut d = notify_data(HWND(h as *mut _));
    write_tip(&mut d, text);
    d.uFlags = NIF_TIP;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let fire = |e| {
        if let Some(h) = HANDLER.get().and_then(|m| m.lock().ok()) {
            if let Some(f) = h.as_ref() {
                f(e);
            }
        }
    };
    match msg {
        CALLBACK => {
            match (lp.0 as u32) & 0xFFFF {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => fire(TrayEvent::Open),
                WM_RBUTTONUP | WM_CONTEXTMENU => unsafe {
                    if let Ok(menu) = CreatePopupMenu() {
                        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, w!("Open procwatch"));
                        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
                        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("Exit"));
                        let mut pt = POINT::default();
                        let _ = GetCursorPos(&mut pt);
                        // Needed so the menu closes when the user clicks elsewhere.
                        let _ = SetForegroundWindow(hwnd);
                        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
                        let _ = DestroyMenu(menu);
                        match cmd.0 as usize {
                            CMD_OPEN => fire(TrayEvent::Open),
                            CMD_EXIT => fire(TrayEvent::Exit),
                            _ => {}
                        }
                    }
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => unsafe {
            ICON_HWND.store(0, std::sync::atomic::Ordering::Release);
            let _ = Shell_NotifyIconW(NIM_DELETE, &notify_data(hwnd));
            let _ = DestroyWindow(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Shows the tray icon; `on_event` is called (on the tray thread) for clicks and menu choices.
pub fn show(on_event: Handler) -> Tray {
    *HANDLER.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(on_event);
    let hwnd = std::sync::Arc::new(std::sync::atomic::AtomicIsize::new(0));
    let out = hwnd.clone();
    std::thread::Builder::new()
        .name("procwatch-tray".into())
        .spawn(move || unsafe {
            let class = w!("procwatch-tray");
            let module = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(proc),
                lpszClassName: class,
                hInstance: module.into(),
                ..Default::default()
            };
            RegisterClassW(&wc);
            let Ok(h) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("procwatch tray"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                Some(module.into()),
                None,
            ) else {
                eprintln!("procwatch: tray icon unavailable ({})", windows::core::Error::from_thread().message());
                return;
            };
            let mut d = notify_data(h);
            d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            d.uCallbackMessage = CALLBACK;
            // The app's own icon from the exe, else Windows' generic application icon.
            let exe: Vec<u16> = std::env::current_exe()
                .map(|p| p.to_string_lossy().encode_utf16().chain([0]).collect())
                .unwrap_or_default();
            let mut icon = HICON::default();
            let _ = windows::Win32::UI::Shell::ExtractIconExW(PCWSTR(exe.as_ptr()), 0, None, Some(&mut icon), 1);
            d.hIcon = if icon.is_invalid() { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() } else { icon };
            let _ = windows::Win32::UI::Shell::Shell_NotifyIconW(NIM_ADD, &d);
            out.store(h.0 as isize, std::sync::atomic::Ordering::Release);
            ICON_HWND.store(h.0 as isize, std::sync::atomic::Ordering::Release);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        })
        .ok();
    Tray { hwnd }
}
