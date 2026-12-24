//! HTTPS through WinHTTP (built into Windows, so nothing extra is shipped): the speed test and
//! update checks. Only HTTPS; redirects are followed (GitHub's downloads redirect to its file host),
//! but never from HTTPS down to plain HTTP (WinHTTP's default).
use procwatch_core::actions::ActionError;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

/// A WinHTTP handle, closed on drop.
pub(super) struct H(pub(super) *mut c_void);

impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

pub(super) fn last_error(what: &str) -> ActionError {
    ActionError::Other(format!("{what}: {}", windows::core::Error::from_thread().message()))
}

/// A session and a connection to `host` on port 443.
pub(super) fn session(host: &str) -> Result<(H, H), ActionError> {
    let s = H(unsafe {
        WinHttpOpen(w!("procwatch"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
    });
    if s.0.is_null() {
        return Err(last_error("Couldn't start the connection"));
    }
    // 10 s to resolve, 5 s to connect (an address that doesn't answer by then won't; `get` tries
    // again), 30 s without data before giving up.
    let _ = unsafe { WinHttpSetTimeouts(s.0, 10_000, 5_000, 30_000, 30_000) };
    let h: Vec<u16> = host.encode_utf16().chain([0]).collect();
    let c = H(unsafe { WinHttpConnect(s.0, PCWSTR(h.as_ptr()), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if c.0.is_null() {
        return Err(last_error(&format!("Couldn't reach {host}")));
    }
    Ok((s, c))
}

pub(super) fn request(c: &H, verb: PCWSTR, path: &str) -> Result<H, ActionError> {
    let p: Vec<u16> = path.encode_utf16().chain([0]).collect();
    let r = H(unsafe {
        WinHttpOpenRequest(
            c.0,
            verb,
            PCWSTR(p.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if r.0.is_null() {
        return Err(last_error("Couldn't open the request"));
    }
    Ok(r)
}

pub(super) fn status(r: &H) -> u32 {
    let mut code = 0u32;
    let mut len = 4u32;
    let _ = unsafe {
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut code as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
    };
    code
}

/// GETs an `https://` URL and returns the body, at most `max` bytes. `progress` counts bytes read.
pub fn get(url: &str, max: u64, progress: &AtomicU64) -> Result<Vec<u8>, ActionError> {
    // Redirects are followed here, not by WinHTTP: its own following stalled until the timeout
    // on GitHub's jump from github.com to its download host (the network itself answers at once).
    let mut url = url.to_string();
    for _ in 0..5 {
        match fetch_retrying(&url, max, progress)? {
            Fetched::Body(b) => return Ok(b),
            Fetched::Moved(to) => url = to,
        }
    }
    Err(ActionError::Other("Too many redirects.".into()))
}

/// A host answers from several addresses, and one of them can be unreachable from a given network
/// (it happened with GitHub's download host): a connection that times out is tried again, which
/// usually lands on another address. Other failures are reported at once.
fn fetch_retrying(url: &str, max: u64, progress: &AtomicU64) -> Result<Fetched, ActionError> {
    let mut last = None;
    for _ in 0..4 {
        let before = progress.load(Ordering::Relaxed);
        match fetch(url, max, progress) {
            Err(e) if e.to_string().contains("WinHTTP error 12002") => {
                // Nothing counted twice if a download stopped part way.
                progress.store(before, Ordering::Relaxed);
                last = Some(e);
            }
            r => return r,
        }
    }
    Err(last.expect("tried at least once"))
}

enum Fetched {
    Body(Vec<u8>),
    Moved(String),
}

fn fetch(url: &str, max: u64, progress: &AtomicU64) -> Result<Fetched, ActionError> {
    let rest =
        url.strip_prefix("https://").ok_or_else(|| ActionError::Other("Only HTTPS addresses are fetched.".into()))?;
    let (host, path) = rest.split_once('/').map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let (_s, c) = session(host)?;
    let r = request(&c, w!("GET"), &path)?;
    let mut off = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
    let _ = unsafe {
        WinHttpSetOption(
            Some(r.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(std::slice::from_raw_parts((&mut off as *mut u32).cast(), 4)),
        )
    };
    unsafe { WinHttpSendRequest(r.0, None, None, 0, 0, 0) }
        .map_err(|e| ActionError::Other(format!("Couldn't reach {host}: {}", describe(&e))))?;
    unsafe { WinHttpReceiveResponse(r.0, std::ptr::null_mut()) }
        .map_err(|e| ActionError::Other(format!("No answer from {host}: {}", describe(&e))))?;
    match status(&r) {
        200 => {}
        301 | 302 | 303 | 307 | 308 => {
            // Only to another HTTPS address (`fetch` refuses anything else).
            return location(&r)
                .map(Fetched::Moved)
                .ok_or_else(|| ActionError::Other(format!("{host} redirected without saying where")));
        }
        code => return Err(ActionError::Other(format!("{host} answered {code}"))),
    }
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut n = 0u32;
        unsafe { WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
            .map_err(|e| ActionError::Other(format!("The download stopped: {}", e.message())))?;
        if n == 0 {
            break;
        }
        if out.len() as u64 + n as u64 > max {
            return Err(ActionError::Other("The download was larger than expected.".into()));
        }
        out.extend_from_slice(&buf[..n as usize]);
        progress.fetch_add(n as u64, Ordering::Relaxed);
    }
    Ok(Fetched::Body(out))
}

/// The response's Location header.
fn location(r: &H) -> Option<String> {
    let mut buf = vec![0u16; 8192];
    let mut len = (buf.len() * 2) as u32;
    unsafe {
        WinHttpQueryHeaders(
            r.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize / 2]))
}

/// WinHTTP's own errors (12xxx) have no system message text: name the code instead of a blank.
fn describe(e: &windows::core::Error) -> String {
    let m = e.message();
    if m.trim().is_empty() {
        format!("WinHTTP error {}", e.code().0 & 0xFFFF)
    } else {
        m
    }
}

/// SHA-256 of `data` (Windows' own implementation, CNG).
pub fn sha256(data: &[u8]) -> Option<[u8; 32]> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) }.ok().ok()?;
    Some(out)
}
