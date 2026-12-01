//! Looks for procwatch's tray window (to check a running procwatch).
fn main() {
    let found = unsafe {
        windows::Win32::UI::WindowsAndMessaging::FindWindowExW(
            Some(windows::Win32::UI::WindowsAndMessaging::HWND_MESSAGE),
            None,
            windows::core::w!("procwatch-tray"),
            windows::core::PCWSTR::null(),
        )
    };
    println!("tray window: {:?}", found);
    // `find_tray click`: send it a left-click, as Windows does when the icon is clicked.
    if let (Some("click"), Ok(h)) = (std::env::args().nth(1).as_deref(), found) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(h),
                0x8001,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0x0202),
            );
        }
        println!("clicked");
    }
}
