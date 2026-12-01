//! Snap layouts on procwatch's own maximise button (Windows 11). Windows shows its layout flyout
//! only over a window's maximise button, which it finds by asking the window (WM_NCHITTEST). The
//! window procedure is subclassed to answer "maximise button" over the drawn one and to handle its
//! clicks, since those then arrive as non-client messages egui never sees.
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::Relaxed};
use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The drawn button in client pixels (left, top, right, bottom); all zero when there is none.
static BUTTON: [AtomicI32; 4] = [AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0), AtomicI32::new(0)];
static HOVER: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(false);
/// Asks the app to redraw (the hover highlight changed).
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Subclasses `hwnd` once. `wake` asks the app for a frame.
pub fn install(hwnd: isize, wake: Box<dyn Fn() + Send + Sync>) {
    if WAKE.set(wake).is_err() {
        return;
    }
    unsafe {
        let _ = SetWindowSubclass(HWND(hwnd as *mut _), Some(proc), 1, 0);
    }
}

/// Where the maximise button is drawn, in client pixels.
pub fn set_button(r: Option<[i32; 4]>) {
    for (a, v) in BUTTON.iter().zip(r.unwrap_or([0; 4])) {
        a.store(v, Relaxed);
    }
}

/// Whether the pointer is over the button (egui doesn't see it there, so it can't tell itself).
pub fn hovered() -> bool {
    HOVER.load(Relaxed)
}

fn set_hover(on: bool) {
    if HOVER.swap(on, Relaxed) != on {
        if let Some(w) = WAKE.get() {
            w();
        }
    }
}

fn over_button(hwnd: HWND, lp: LPARAM) -> bool {
    let mut pt = POINT { x: (lp.0 & 0xFFFF) as i16 as i32, y: ((lp.0 >> 16) & 0xFFFF) as i16 as i32 };
    unsafe {
        let _ = ScreenToClient(hwnd, &mut pt);
    }
    let [l, t, r, b] = [0, 1, 2, 3].map(|i| BUTTON[i].load(Relaxed));
    r > l && pt.x >= l && pt.x < r && pt.y >= t && pt.y < b
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    const HTMAXBUTTON: usize = 9;
    match msg {
        WM_NCHITTEST => {
            if over_button(hwnd, lp) {
                return LRESULT(HTMAXBUTTON as isize);
            }
            set_hover(false);
        }
        WM_NCMOUSEMOVE if wp.0 == HTMAXBUTTON => {
            set_hover(true);
            // Ask for WM_NCMOUSELEAVE, or the highlight stays when the pointer leaves the window.
            let mut t = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE | TME_NONCLIENT,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            // Passed on: the default handling is what opens the Snap layouts flyout.
        }
        WM_NCMOUSELEAVE => {
            set_hover(false);
            PRESSED.store(false, Relaxed);
        }
        // Handled here: the default would draw and track an old-style button of its own.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 == HTMAXBUTTON => {
            PRESSED.store(true, Relaxed);
            return LRESULT(0);
        }
        WM_NCLBUTTONUP if wp.0 == HTMAXBUTTON => {
            if PRESSED.swap(false, Relaxed) {
                unsafe {
                    let _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
