//! Loaded kernel drivers with their file details, and whether each is signed: embedded signature
//! or (for most of Windows' own drivers) a signed catalog, the way Windows checks drivers.
use procwatch_core::drivers::Driver;
use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Security::Cryptography::Catalog::{
    CryptCATAdminAcquireContext2, CryptCATAdminCalcHashFromFileHandle2, CryptCATAdminEnumCatalogFromHash,
    CryptCATAdminReleaseCatalogContext, CryptCATAdminReleaseContext, CryptCATCatalogInfoFromContext, CATALOG_INFO,
};
use windows::Win32::Security::Cryptography::{szOID_ORGANIZATION_NAME, CertGetNameStringW, CERT_NAME_ATTR_TYPE};
use windows::Win32::Security::WinTrust::{
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust, DRIVER_ACTION_VERIFY,
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE,
    WTD_STATEACTION_VERIFY, WTD_UI_NONE,
};
use windows::Win32::Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING};

/// Kernel paths ("\SystemRoot\system32\drivers\x.sys", "\??\C:\...") as normal paths.
fn normal_path(kernel: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let lower = kernel.to_ascii_lowercase();
    if lower.starts_with(r"\systemroot\") {
        PathBuf::from(format!(r"{root}\{}", &kernel[12..]))
    } else if let Some(rest) = kernel.strip_prefix(r"\??\") {
        PathBuf::from(rest)
    } else if lower.starts_with(r"system32\") {
        PathBuf::from(format!(r"{root}\{kernel}"))
    } else {
        PathBuf::from(kernel)
    }
}

/// `RTL_PROCESS_MODULE_INFORMATION` (x64): one loaded kernel module.
#[repr(C)]
struct ModuleInfo {
    section: usize,
    mapped_base: usize,
    image_base: usize,
    image_size: u32,
    flags: u32,
    load_order: u16,
    init_order: u16,
    load_count: u16,
    file_name_offset: u16,
    full_path: [u8; 256],
}

const SYSTEM_MODULE_INFORMATION: i32 = 11;

/// Kernel module paths. `SystemModuleInformation` still gives names and paths without
/// administrator rights (only the addresses are hidden since Windows 8.1); `EnumDeviceDrivers`
/// does not: unelevated it returns blank addresses, and every name lookup then says ntoskrnl.exe.
fn module_paths() -> Vec<String> {
    use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
    let mut size = 0u32;
    unsafe {
        let _ = NtQuerySystemInformation(
            SYSTEM_INFORMATION_CLASS(SYSTEM_MODULE_INFORMATION),
            std::ptr::null_mut(),
            0,
            &mut size,
        );
    }
    let mut buf = vec![0u64; (size as usize + 4096).div_ceil(8)];
    let len = (buf.len() * 8) as u32;
    if unsafe {
        NtQuerySystemInformation(
            SYSTEM_INFORMATION_CLASS(SYSTEM_MODULE_INFORMATION),
            buf.as_mut_ptr().cast(),
            len,
            &mut size,
        )
    }
    .is_err()
    {
        return Vec::new();
    }
    // RTL_PROCESS_MODULES: a u32 count, then the entries at the next 8-byte boundary.
    let count = unsafe { *(buf.as_ptr() as *const u32) } as usize;
    let max = (buf.len() * 8 - 8) / std::mem::size_of::<ModuleInfo>();
    let entries =
        unsafe { std::slice::from_raw_parts((buf.as_ptr() as *const u8).add(8) as *const ModuleInfo, count.min(max)) };
    entries
        .iter()
        .map(|m| {
            let end = m.full_path.iter().position(|&b| b == 0).unwrap_or(m.full_path.len());
            String::from_utf8_lossy(&m.full_path[..end]).into_owned()
        })
        .filter(|p| !p.is_empty())
        .collect()
}

pub fn drivers() -> Vec<Driver> {
    module_paths()
        .into_iter()
        .map(|p| normal_path(&p))
        .map(|path| {
            let name =
                path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
            let exists = path.is_file();
            let field = |f| exists.then(|| super::details::version_string(&path, f)).flatten();
            Driver {
                description: field("FileDescription"),
                provider: field("CompanyName"),
                version: field("FileVersion"),
                name,
                path: exists.then_some(path.clone()),
            }
        })
        .collect()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Runs WinVerifyTrust with `data` and releases its state. True when trusted.
fn verify(action: windows::core::GUID, data: WINTRUST_DATA) -> bool {
    verify_then(action, data, |_| true)
}

/// Like `verify`, but when trusted also asks `inspect` about the verified signature (the state
/// handle is still open then). The state is closed on every path, trusted or not.
fn verify_then(action: windows::core::GUID, mut data: WINTRUST_DATA, inspect: impl FnOnce(HANDLE) -> bool) -> bool {
    let mut action = action;
    data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
    data.dwUIChoice = WTD_UI_NONE;
    // Offline: no revocation lookups, cached certificates only. Never a network call.
    data.fdwRevocationChecks = WTD_REVOKE_NONE;
    data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
    data.dwStateAction = WTD_STATEACTION_VERIFY;
    let r = unsafe { WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as *mut _) };
    let ok = r == 0 && inspect(data.hWVTStateData);
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(HWND::default(), &mut action, &mut data as *mut _ as *mut _) };
    ok
}

/// The Organization (O=) of the leaf certificate that signed a verified file, from WinVerifyTrust's
/// open state. None when there is no signer or the certificate has no O= attribute.
fn signer_org(state: HANDLE) -> Option<String> {
    unsafe {
        let prov = WTHelperProvDataFromStateData(state);
        if prov.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(prov, 0, false, 0);
        if signer.is_null() || (*signer).csCertChain == 0 || (*signer).pasCertChain.is_null() {
            return None;
        }
        let cert = (*(*signer).pasCertChain).pCert;
        if cert.is_null() {
            return None;
        }
        let oid = Some(szOID_ORGANIZATION_NAME.0 as *const core::ffi::c_void);
        let len = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid, None);
        // 1 means only the terminating NUL: the attribute is missing.
        if len <= 1 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        let n = CertGetNameStringW(cert, CERT_NAME_ATTR_TYPE, 0, oid, Some(&mut buf));
        Some(String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]))
    }
}

/// Whether a driver file is signed, either inside the file or through a signed catalog.
/// `None` when the file can't be read.
pub fn driver_signed(path: &Path) -> Option<bool> {
    let p = wide(&path.to_string_lossy());
    if embedded_signed(&p) {
        return Some(true);
    }
    catalog_signed(path, &p)
}

/// Whether the file (NUL-terminated wide path) carries its own valid Authenticode signature that
/// chains to a trusted root. Catalogs are not consulted.
pub(crate) fn embedded_signed(wide_path: &[u16]) -> bool {
    embedded_check(wide_path, |_| true)
}

/// Like `embedded_signed`, and the signing certificate's Organization is exactly `org`. A valid
/// signature alone only proves someone with a trusted certificate signed it, not who.
pub(crate) fn signed_by(wide_path: &[u16], org: &str) -> bool {
    embedded_check(wide_path, |state| signer_org(state).as_deref() == Some(org))
}

fn embedded_check(wide_path: &[u16], inspect: impl FnOnce(HANDLE) -> bool) -> bool {
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide_path.as_ptr()),
        ..Default::default()
    };
    let embedded = WINTRUST_DATA {
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        ..Default::default()
    };
    verify_then(WINTRUST_ACTION_GENERIC_VERIFY_V2, embedded, inspect)
}

fn catalog_signed(path: &Path, wide_path: &[u16]) -> Option<bool> {
    let h = unsafe {
        CreateFileW(
            PCWSTR(wide_path.as_ptr()),
            0x8000_0000, /* GENERIC_READ */
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    }
    .ok()?;
    let close = |h: HANDLE| unsafe {
        let _ = CloseHandle(h);
    };
    let mut admin = 0isize;
    if unsafe { CryptCATAdminAcquireContext2(&mut admin, Some(&DRIVER_ACTION_VERIFY), w!("SHA256"), None, None) }
        .is_err()
    {
        close(h);
        return None;
    }
    let mut size = 0u32;
    let _ = unsafe { CryptCATAdminCalcHashFromFileHandle2(admin, h, &mut size, None, None) };
    let mut hash = vec![0u8; size as usize];
    let ok = size > 0
        && unsafe { CryptCATAdminCalcHashFromFileHandle2(admin, h, &mut size, Some(hash.as_mut_ptr()), None) }.is_ok();
    close(h);
    let mut signed = Some(false);
    if ok {
        let cat = unsafe { CryptCATAdminEnumCatalogFromHash(admin, &hash, None, None) };
        if cat != 0 {
            let mut info = CATALOG_INFO { cbStruct: std::mem::size_of::<CATALOG_INFO>() as u32, ..Default::default() };
            if unsafe { CryptCATCatalogInfoFromContext(cat, &mut info, 0) }.is_ok() {
                let tag: String = hash.iter().map(|b| format!("{b:02X}")).collect();
                let tag = wide(&tag);
                let member = wide(&path.to_string_lossy());
                let mut c = WINTRUST_CATALOG_INFO {
                    cbStruct: std::mem::size_of::<WINTRUST_CATALOG_INFO>() as u32,
                    pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
                    pcwszMemberTag: PCWSTR(tag.as_ptr()),
                    pcwszMemberFilePath: PCWSTR(member.as_ptr()),
                    hCatAdmin: admin,
                    ..Default::default()
                };
                let data = WINTRUST_DATA {
                    dwUnionChoice: WTD_CHOICE_CATALOG,
                    Anonymous: WINTRUST_DATA_0 { pCatalog: &mut c },
                    ..Default::default()
                };
                signed = Some(verify(DRIVER_ACTION_VERIFY, data));
            }
            unsafe {
                let _ = CryptCATAdminReleaseCatalogContext(admin, cat, 0);
            }
        }
    } else {
        signed = None;
    }
    unsafe {
        let _ = CryptCATAdminReleaseContext(admin, 0);
    }
    signed
}

#[cfg(test)]
mod tests {
    // RTL_PROCESS_MODULE_INFORMATION is 296 bytes on x64; any other size reads every entry after
    // the first from the wrong place.
    #[test]
    fn module_entry_matches_windows_layout() {
        assert_eq!(std::mem::size_of::<super::ModuleInfo>(), 296);
    }

    // Unelevated, the old method named every driver ntoskrnl.exe.
    #[test]
    fn lists_real_drivers_without_admin() {
        let d = super::drivers();
        assert!(d.len() > 50, "{}", d.len());
        let distinct: std::collections::HashSet<_> = d.iter().map(|x| x.name.to_lowercase()).collect();
        assert!(distinct.len() > 50 && distinct.contains("ntfs.sys"), "{distinct:?}");
    }

    // Guards the Intel-only DLL load: a validly signed DLL from someone else must be refused, and
    // the real signer's O= must still be read (a broken read would refuse Intel's too).
    #[test]
    fn signer_org_is_read_not_assumed() {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let k = super::wide(&format!(r"{root}\System32\kernel32.dll"));
        assert!(!super::signed_by(&k, "Intel Corporation"));
        assert!(super::signed_by(&k, "Microsoft Corporation"));
    }
}
