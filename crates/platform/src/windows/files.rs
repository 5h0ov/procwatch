//! Files and drives for the Disk space page: the drives with their free space, a folder picker,
//! and deleting to the Recycle Bin.
use procwatch_core::actions::ActionError;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};

/// A drive: root path, label, total and free bytes.
pub struct Volume {
    pub root: PathBuf,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOVABLE: u32 = 2;

/// Fixed and removable drives that are ready (an empty card reader is skipped).
pub fn volumes() -> Vec<Volume> {
    let mut buf = vec![0u16; 512];
    let n = unsafe { GetLogicalDriveStringsW(Some(&mut buf)) } as usize;
    buf[..n.min(buf.len())]
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .filter_map(|root| {
            let w: Vec<u16> = root.iter().copied().chain([0]).collect();
            let kind = unsafe { GetDriveTypeW(PCWSTR(w.as_ptr())) };
            if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
                return None;
            }
            let (mut free, mut total) = (0u64, 0u64);
            unsafe { GetDiskFreeSpaceExW(PCWSTR(w.as_ptr()), Some(&mut free), Some(&mut total), None) }.ok()?;
            let mut name = vec![0u16; 261];
            let _ = unsafe { GetVolumeInformationW(PCWSTR(w.as_ptr()), Some(&mut name), None, None, None, None) };
            let end = name.iter().position(|&c| c == 0).unwrap_or(0);
            Some(Volume {
                root: PathBuf::from(String::from_utf16_lossy(root)),
                label: String::from_utf16_lossy(&name[..end]),
                total,
                free,
            })
        })
        .collect()
}

/// Moves a file or folder to the Recycle Bin (the caller has already asked the user).
pub fn recycle(path: &Path) -> Result<(), ActionError> {
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };
    // A list of paths, each ending in a NUL, with one more NUL at the end.
    let from: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO.0 | FOF_NOCONFIRMATION.0 | FOF_NOERRORUI.0 | FOF_SILENT.0) as u16,
        ..Default::default()
    };
    match unsafe { SHFileOperationW(&mut op) } {
        0 if !op.fAnyOperationsAborted.as_bool() => Ok(()),
        0 => Err(ActionError::Cancelled),
        5 => Err(ActionError::AccessDenied),
        e => Err(ActionError::Other(format!(
            "Windows couldn't move it to the Recycle Bin (error {e}). It may be in use."
        ))),
    }
}

/// Windows' own folder picker. `None` when cancelled. Blocks until closed: call off the UI thread.
pub fn pick_folder() -> Option<PathBuf> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = (|| {
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let o = d.GetOptions().ok()?;
            d.SetOptions(o | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            d.Show(None).ok()?;
            let item = d.GetResult().ok()?;
            let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        })();
        CoUninitialize();
        r
    }
}
