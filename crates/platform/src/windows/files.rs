//! Files and drives for the Disk space page: the drives with their free space, a folder picker,
//! and deleting to the Recycle Bin.
use procwatch_core::actions::ActionError;
use procwatch_core::diskscan::{list_std, Entry, Source};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
};

/// A drive: root path, label, total and free bytes.
#[derive(Clone)]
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

/// How the Disk space scan reads folders: a whole batch of entries per call, with the space each file
/// takes and which file it is, and nothing opened but the folder.
pub fn disk_source() -> Source {
    Source { list, prepare }
}

fn prepare() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
    // The scan keeps most cores busy for a few seconds: games and other programs go first.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    super::elevation::read_any_folder();
}

fn list(dir: &Path, each: &mut dyn FnMut(Entry)) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    /// Set in the tag of links and junctions, and not of cloud-sync folders (OneDrive, Phone Link's
    /// CrossDevice), which are reparse points too but whose contents count.
    const STANDS_FOR_ANOTHER: u32 = 0x2000_0000;
    // Kept online only: reading the file would download it.
    let away = FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;
    thread_local!(static BATCH: std::cell::RefCell<Vec<u64>> = std::cell::RefCell::new(vec![0; 8192]));

    let folder = std::fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(dir)?;
    let handle = HANDLE(folder.as_raw_handle());
    BATCH.with_borrow_mut(|batch| {
        let size = std::mem::size_of_val(&batch[..]) as u32;
        let mut first = true;
        loop {
            let read = unsafe {
                GetFileInformationByHandleEx(handle, FileIdBothDirectoryInfo, batch.as_mut_ptr().cast(), size)
            };
            match read {
                Ok(()) => {}
                Err(e) if e.code() == ERROR_NO_MORE_FILES.to_hresult() => return Ok(()),
                // Some network drives and file systems can't list this way.
                Err(_) if first => return list_std(dir, each),
                Err(e) => return Err(e.into()),
            }
            first = false;
            let mut at = batch.as_ptr() as *const u8;
            loop {
                // SAFETY: Windows filled `batch` with a chain of these records, 8-byte aligned; the
                // offsets and name lengths are its own and stay within the batch.
                let (e, name) = unsafe {
                    let e = &*(at as *const FILE_ID_BOTH_DIR_INFO);
                    let name = (&raw const (*(at as *const FILE_ID_BOTH_DIR_INFO)).FileName) as *const u16;
                    (e, std::slice::from_raw_parts(name, e.FileNameLength as usize / 2))
                };
                let is = |a: FILE_FLAGS_AND_ATTRIBUTES| e.FileAttributes & a.0 != 0;
                // For a reparse point this field holds its tag.
                let link = is(FILE_ATTRIBUTE_REPARSE_POINT) && e.EaSize & STANDS_FOR_ANOTHER != 0;
                let dots = matches!(name, [46] | [46, 46]);
                if !dots && !link {
                    each(Entry {
                        name: &std::ffi::OsString::from_wide(name),
                        folder: is(FILE_ATTRIBUTE_DIRECTORY),
                        bytes: e.AllocationSize.max(0) as u64,
                        online: if is(away) { (e.EndOfFile - e.AllocationSize).max(0) as u64 } else { 0 },
                        // File systems without ids give 0 or -1.
                        id: Some(e.FileId as u64).filter(|id| !matches!(*id, 0 | u64::MAX)),
                    });
                }
                if e.NextEntryOffset == 0 {
                    break;
                }
                at = unsafe { at.add(e.NextEntryOffset as usize) };
            }
        }
    })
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
