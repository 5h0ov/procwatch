//! Shows the tray icon for a few seconds and reports whether its window exists.
fn main() {
    let t = procwatch_platform::tray::show(|e| println!("event {e:?}"));
    std::thread::sleep(std::time::Duration::from_secs(1));
    let found = unsafe {
        windows::Win32::UI::WindowsAndMessaging::FindWindowExW(
            Some(windows::Win32::UI::WindowsAndMessaging::HWND_MESSAGE),
            None,
            windows::core::w!("procwatch-tray"),
            windows::core::PCWSTR::null(),
        )
    };
    println!("tray: {} window: {:?}", t.is_some(), found);
    std::thread::sleep(std::time::Duration::from_secs(4));
}
