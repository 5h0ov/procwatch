//! A program's icon as RGBA pixels, from the same source Explorer and Task Manager use.
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON,
    SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

/// The exe's icon (32×32, drawn smaller so it stays sharp on high-DPI screens): width, height
/// and RGBA rows. Also takes an app package's place in the Start menu
/// (`packages::icon`). `None` when the file has none or can't be read (protected processes).
pub fn exe_icon(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    // The shell lookup needs COM on the calling thread; set it up once per thread.
    thread_local!(static COM: () = unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    });
    COM.with(|_| {});
    // An empty path asks for Windows' generic program icon (what Task Manager shows for
    // processes whose file it can't open): the icon for the ".exe" file type, no file needed.
    let generic = path.as_os_str().is_empty();
    // ",0" is the file's main icon, which the shell gives anyway.
    let path = path.to_str().and_then(|p| p.strip_suffix(",0")).map_or(path, Path::new);
    let wide: Vec<u16> = if generic {
        std::ffi::OsStr::new("program.exe").encode_wide_null()
    } else {
        path.as_os_str().encode_wide_null()
    };
    if path.starts_with(super::packages::START_MENU) {
        return unsafe { start_menu_icon(&wide) };
    }
    if let Some((file, index)) = numbered(&path.to_string_lossy()) {
        return numbered_icon(file, index);
    }
    let mut info = SHFILEINFOW::default();
    let flags =
        if generic { SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES } else { SHGFI_ICON | SHGFI_LARGEICON };
    let ok = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            if generic { FILE_ATTRIBUTE_NORMAL } else { FILE_FLAGS_AND_ATTRIBUTES(0) },
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        )
    };
    if ok == 0 || info.hIcon.is_invalid() {
        return None;
    }
    let out = unsafe { pixels(info.hIcon) };
    unsafe {
        let _ = DestroyIcon(info.hIcon);
    }
    out
}

/// The file and icon number of a location like `C:\App\app.exe,3`. A DLL's is 0 when it isn't given: the
/// shell shows every DLL as a gear, not as the icon inside. `None` for a plain file.
fn numbered(location: &str) -> Option<(&str, i32)> {
    if let Some((file, n)) = location.rsplit_once(',') {
        if let Ok(n) = n.trim().parse() {
            return Some((file.trim(), n));
        }
    }
    location.to_ascii_lowercase().ends_with(".dll").then_some((location, 0))
}

fn numbered_icon(file: &str, index: i32) -> Option<(u32, u32, Vec<u8>)> {
    let wide = std::ffi::OsStr::new(file).encode_wide_null();
    let mut icon = HICON::default();
    unsafe {
        let found = ExtractIconExW(PCWSTR(wide.as_ptr()), index, Some(&mut icon), None, 1);
        if found == 0 || icon.is_invalid() {
            return None;
        }
        let out = pixels(icon);
        let _ = DestroyIcon(icon);
        out
    }
}

/// The picture the Start menu shows for an app package; it has no icon file of its own.
unsafe fn start_menu_icon(place: &[u16]) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(place.as_ptr()), None).ok()?;
        let picture = item.GetImage(SIZE { cx: 32, cy: 32 }, SIIGBF_ICONONLY).ok()?;
        let out = bitmap_pixels(picture);
        let _ = DeleteObject(HGDIOBJ(picture.0));
        let (w, h, mut rgba) = out?;
        // Its colours are already multiplied by their opacity; an icon's aren't.
        for p in rgba.as_chunks_mut::<4>().0 {
            let a = p[3] as u16;
            for c in &mut p[..3] {
                *c = (*c as u16 * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            }
        }
        Some((w, h, rgba))
    }
}

unsafe fn pixels(icon: HICON) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut ii = ICONINFO::default();
        GetIconInfo(icon, &mut ii).ok()?;
        let out = if ii.hbmColor.is_invalid() { None } else { bitmap_pixels(ii.hbmColor) };
        let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
        out
    }
}

unsafe fn bitmap_pixels(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let mut bm = BITMAP::default();
        GetObjectW(HGDIOBJ(bitmap.0), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _));
        let (w, h) = (bm.bmWidth.max(0) as u32, bm.bmHeight.max(0) as u32);
        if w == 0 || h == 0 || w > 256 || h > 256 {
            return None;
        }
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down rows
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let got = GetDIBits(dc, bitmap, 0, h, Some(bgra.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteDC(dc);
        if got == 0 {
            return None;
        }
        // Old icons have no alpha channel (all zero): treat them as opaque, or they'd be invisible.
        let has_alpha = bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 0);
        for p in bgra.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            if !has_alpha {
                p[3] = 255;
            }
        }
        Some((w, h, bgra))
    }
}

trait WideNull {
    fn encode_wide_null(&self) -> Vec<u16>;
}

impl WideNull for std::ffi::OsStr {
    fn encode_wide_null(&self) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        self.encode_wide().chain([0]).collect()
    }
}
