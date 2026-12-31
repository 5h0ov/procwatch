//! Small registry helpers shared by the readers that use it (startup apps, installed apps).
use procwatch_core::actions::ActionError;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, WIN32_ERROR,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, HKEY, KEY_WOW64_64KEY, REG_SAM_FLAGS,
};

/// An open registry key, closed on drop.
pub struct Key(pub HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn check(e: WIN32_ERROR) -> Result<(), ActionError> {
    match e {
        ERROR_SUCCESS => Ok(()),
        ERROR_ACCESS_DENIED => Err(ActionError::AccessDenied),
        ERROR_FILE_NOT_FOUND => Err(ActionError::NotFound),
        e => Err(ActionError::Other(windows::core::Error::from(e.to_hresult()).message())),
    }
}

/// Opens `path` under `root` in the 64-bit view (32-bit keys are addressed as WOW6432Node paths).
pub fn open(root: HKEY, path: &str, access: REG_SAM_FLAGS) -> Result<Key, ActionError> {
    let p = wide(path);
    let mut k = HKEY::default();
    check(unsafe { RegOpenKeyExW(root, PCWSTR(p.as_ptr()), None, access | KEY_WOW64_64KEY, &mut k) })?;
    Ok(Key(k))
}

/// Every value in a key as (name, data bytes).
pub fn values(k: &Key) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    // One pair of buffers for the whole key. A value's name has at most 16,383 characters; its data
    // has no limit, so that buffer grows when a value needs more.
    let mut name = vec![0u16; 16_384];
    let mut data = vec![0u8; 4096];
    let mut i = 0;
    loop {
        let mut name_len = name.len() as u32;
        let mut data_len = data.len() as u32;
        let r = unsafe {
            RegEnumValueW(
                k.0,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        if r == ERROR_NO_MORE_ITEMS {
            break;
        }
        if r == ERROR_MORE_DATA && data_len as usize > data.len() {
            data.resize(data_len as usize, 0);
            continue;
        }
        i += 1;
        if r == ERROR_SUCCESS {
            out.push((String::from_utf16_lossy(&name[..name_len as usize]), data[..data_len as usize].to_vec()));
        }
    }
    out
}

/// Names of a key's subkeys.
pub fn subkeys(k: &Key) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = vec![0u16; 512];
        let mut len = name.len() as u32;
        let r = unsafe { RegEnumKeyExW(k.0, i, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) };
        if r == ERROR_NO_MORE_ITEMS {
            break;
        }
        if r == ERROR_SUCCESS {
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }
    out
}

/// A REG_SZ / REG_EXPAND_SZ value's text.
pub fn text(data: &[u8]) -> String {
    let w: Vec<u16> = data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&w).trim_end_matches('\0').to_string()
}

/// A REG_DWORD value.
pub fn dword(data: &[u8]) -> Option<u32> {
    data.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
