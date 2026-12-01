//! Copying text to the Windows clipboard, for `pw tui` (the app uses egui's own clipboard).
use procwatch_core::actions::ActionError;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;

pub fn copy_text(text: &str) -> Result<(), ActionError> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let fail = |e: windows::core::Error| ActionError::Other(format!("Couldn't copy: {}", e.message()));
    unsafe {
        let mem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2).map_err(fail)?;
        let p = GlobalLock(mem) as *mut u16;
        if p.is_null() {
            let _ = GlobalFree(Some(mem));
            return Err(ActionError::Other("Couldn't copy: out of memory.".into()));
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
        let _ = GlobalUnlock(mem);
        // Another program can hold the clipboard for a moment; one failure isn't worth retrying.
        if let Err(e) = OpenClipboard(None) {
            let _ = GlobalFree(Some(mem));
            return Err(fail(e));
        }
        let r = EmptyClipboard().and_then(|_| SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(mem.0))));
        let _ = CloseClipboard();
        match r {
            // The clipboard owns the memory now.
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = GlobalFree(Some(mem));
                Err(fail(e))
            }
        }
    }
}
