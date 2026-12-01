//! Facts about a process that need a handle: exe path, command line, user, elevation,
//! architecture and description. Read once per process (and once per exe for the description).
use procwatch_core::model::{Pid, ProcessDetails};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use windows::core::{PCWSTR, PWSTR};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{
    GetTokenInformation, LookupAccountSidW, TokenElevation, TokenUser, SID_NAME_USE, TOKEN_ELEVATION, TOKEN_QUERY,
    TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE;
use windows::Win32::System::Threading::{
    IsWow64Process2, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

const PROCESS_COMMAND_LINE_INFORMATION: PROCESSINFOCLASS = PROCESSINFOCLASS(60);

#[derive(Clone, Default)]
pub struct HandleDetails {
    pub exe_path: Option<PathBuf>,
    pub cmdline: Option<String>,
    pub details: ProcessDetails,
}

#[derive(Default)]
pub struct DescriptionCache(HashMap<PathBuf, Option<String>>);

impl DescriptionCache {
    pub fn get(&mut self, path: &Path) -> Option<String> {
        self.0.entry(path.to_path_buf()).or_insert_with(|| file_description(path)).clone()
    }
}

#[repr(C)]
pub(super) struct UnicodeString {
    pub length: u16,
    pub maximum_length: u16,
    pub buffer: *const u16,
}

pub(super) unsafe fn read_unicode(s: &UnicodeString) -> Option<String> {
    if s.buffer.is_null() || s.length == 0 {
        return None;
    }
    let slice = std::slice::from_raw_parts(s.buffer, s.length as usize / 2);
    Some(String::from_utf16_lossy(slice))
}

/// Fields stay `None` when Windows won't open the process (protected and system processes).
pub fn read(pid: Pid, descriptions: &mut DescriptionCache) -> HandleDetails {
    if pid == 0 || pid == 4 {
        return HandleDetails {
            details: ProcessDetails { user: Some("SYSTEM".into()), ..Default::default() },
            ..Default::default()
        };
    }
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return HandleDetails::default();
    };
    let exe_path = image_path(h);
    let (user, elevated) = token_info(h);
    let d = HandleDetails {
        cmdline: command_line(h),
        details: ProcessDetails {
            user,
            elevated,
            arch: arch(h),
            description: exe_path.as_deref().and_then(|p| descriptions.get(p)),
        },
        exe_path,
    };
    unsafe {
        let _ = CloseHandle(h);
    }
    d
}

/// A process's exe file name ("procwatch.exe"), opened with the least rights (works across
/// elevation).
pub fn image_name(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let p = image_path(h);
    unsafe {
        let _ = CloseHandle(h);
    }
    p?.file_name().map(|n| n.to_string_lossy().into_owned())
}

pub(super) fn image_path(h: HANDLE) -> Option<PathBuf> {
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

fn command_line(h: HANDLE) -> Option<String> {
    let mut needed = 0u32;
    let _ =
        unsafe { NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    let mut buf = vec![0u64; needed as usize / 8 + 1];
    let status = unsafe {
        NtQueryInformationProcess(h, PROCESS_COMMAND_LINE_INFORMATION, buf.as_mut_ptr().cast(), needed, &mut needed)
    };
    if status.is_err() {
        return None;
    }
    // SAFETY: on success the buffer starts with a UNICODE_STRING pointing into the same buffer.
    unsafe { read_unicode(&*(buf.as_ptr() as *const UnicodeString)) }
}

fn token_info(h: HANDLE) -> (Option<String>, Option<bool>) {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(h, TOKEN_QUERY, &mut token) }.is_err() {
        return (None, None);
    }
    let user = token_user(token);
    let mut elev = TOKEN_ELEVATION::default();
    let mut len = 0u32;
    let elevated = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elev as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    }
    .ok()
    .map(|_| elev.TokenIsElevated != 0);
    unsafe {
        let _ = CloseHandle(token);
    }
    (user, elevated)
}

fn token_user(token: HANDLE) -> Option<String> {
    let mut len = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut len) };
    let mut buf = vec![0u64; len as usize / 8 + 1];
    unsafe { GetTokenInformation(token, TokenUser, Some(buf.as_mut_ptr().cast()), len, &mut len) }.ok()?;
    let sid = unsafe { (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid };
    let mut name = [0u16; 256];
    let mut domain = [0u16; 256];
    let (mut nlen, mut dlen) = (name.len() as u32, domain.len() as u32);
    let mut use_ = SID_NAME_USE::default();
    unsafe {
        LookupAccountSidW(
            PCWSTR::null(),
            sid,
            Some(PWSTR(name.as_mut_ptr())),
            &mut nlen,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut dlen,
            &mut use_,
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&name[..nlen as usize]))
}

fn arch(h: HANDLE) -> Option<&'static str> {
    let (mut process, mut native) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    unsafe { IsWow64Process2(h, &mut process, Some(&mut native)) }.ok()?;
    // UNKNOWN means "not running under emulation", i.e. the machine's own architecture.
    let m = if process.0 == 0 { native.0 } else { process.0 };
    Some(match m {
        0x8664 => "x64",
        0x014C => "x86",
        0xAA64 => "ARM64",
        0x01C4 => "ARM",
        _ => "Other",
    })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn file_description(path: &Path) -> Option<String> {
    version_string(path, "FileDescription")
}

/// A field from a program's version information ("FileDescription", "CompanyName", ...).
pub(crate) fn version_string(path: &Path, field: &str) -> Option<String> {
    let p = wide(&path.to_string_lossy());
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(p.as_ptr()), None) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    unsafe { GetFileVersionInfoW(PCWSTR(p.as_ptr()), None, size, data.as_mut_ptr().cast()) }.ok()?;
    let query = |sub: &str| -> Option<(*const u8, u32)> {
        let q = wide(sub);
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        unsafe { VerQueryValueW(data.as_ptr().cast(), PCWSTR(q.as_ptr()), &mut ptr, &mut len) }
            .as_bool()
            .then_some((ptr as *const u8, len))
    };
    // First language/codepage pair, then the common US English fallback.
    let mut langs = Vec::new();
    if let Some((ptr, len)) = query(r"\VarFileInfo\Translation") {
        if len >= 4 {
            let lang = unsafe { *(ptr as *const u16) };
            let cp = unsafe { *(ptr as *const u16).add(1) };
            langs.push(format!("{lang:04x}{cp:04x}"));
        }
    }
    langs.push("040904b0".into());
    langs.push("040904e4".into());
    for l in langs {
        if let Some((ptr, len)) = query(&format!(r"\StringFileInfo\{l}\{field}")) {
            if len > 1 {
                let s = unsafe { std::slice::from_raw_parts(ptr as *const u16, len as usize - 1) };
                let d = String::from_utf16_lossy(s).trim().to_string();
                if !d.is_empty() {
                    return Some(d);
                }
            }
        }
    }
    None
}
