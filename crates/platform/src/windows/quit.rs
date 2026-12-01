//! "Please quit" from another process (the installer, before it replaces the exe), through a
//! named event. A window message can't do it: an elevated procwatch doesn't take messages from the
//! normal-rights installer, and closing it by force loses what wasn't saved yet. The event is made
//! settable from normal rights on purpose, for the user's own interactive processes only.
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE, INFINITE,
};

/// Per sign-in session ("Local\"), so one user's installer never closes another user's procwatch.
const NAME: PCWSTR = w!("Local\\procwatch-quit");

/// Calls `on_quit` (on its own thread) when another process asks procwatch to quit.
pub fn listen(on_quit: Box<dyn Fn() + Send>) {
    // Interactive users may wait on and set it (GA), and the low-integrity mandatory label (NW)
    // lets a normal-rights process set it when procwatch runs elevated (no write up otherwise).
    let sddl = w!("D:(A;;GA;;;IU)(A;;GA;;;SY)S:(ML;;NW;;;LW)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    // SAFETY: a constant, valid SDDL string; `sd` is freed below.
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl, SDDL_REVISION_1, &mut sd, None) }.is_err() {
        return;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    // Auto-reset, not set yet.
    let event = unsafe { CreateEventW(Some(&sa), false, false, NAME) };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    let Ok(event) = event else { return };
    let raw = event.0 as isize;
    let _ = std::thread::Builder::new().name("procwatch-quit".into()).spawn(move || {
        let event = HANDLE(raw as *mut _);
        // SAFETY: the handle stays open for the life of the process (never closed here).
        if unsafe { WaitForSingleObject(event, INFINITE) } == WAIT_OBJECT_0 {
            on_quit();
        }
    });
}

/// Asks a running procwatch to quit. True if one was listening (it's now closing).
pub fn request() -> bool {
    // SAFETY: opening a named event by a constant name; closed right after.
    match unsafe { OpenEventW(EVENT_MODIFY_STATE, false, NAME) } {
        Ok(h) => unsafe {
            let ok = SetEvent(h).is_ok();
            let _ = CloseHandle(h);
            ok
        },
        Err(_) => false,
    }
}
