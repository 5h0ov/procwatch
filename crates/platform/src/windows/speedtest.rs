//! Internet speed test through WinHTTP (built into Windows, so nothing extra is shipped), against
//! Cloudflare's public speed test (speed.cloudflare.com: no account, no tracking cookies). Runs only
//! when the user clicks Run. Times only the data transfer, not connecting.
use procwatch_core::actions::ActionError;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

pub const HOST: &str = "speed.cloudflare.com";

/// A WinHTTP handle, closed on drop.
struct H(*mut c_void);

impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn last_error(what: &str) -> ActionError {
    ActionError::Other(format!("{what}: {}", windows::core::Error::from_thread().message()))
}

fn session() -> Result<(H, H), ActionError> {
    let s = H(unsafe {
        WinHttpOpen(w!("procwatch"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
    });
    if s.0.is_null() {
        return Err(last_error("Couldn't start the connection"));
    }
    // 10 s to resolve / connect, 30 s without data before giving up.
    let _ = unsafe { WinHttpSetTimeouts(s.0, 10_000, 10_000, 30_000, 30_000) };
    let host: Vec<u16> = HOST.encode_utf16().chain([0]).collect();
    let c = H(unsafe { WinHttpConnect(s.0, PCWSTR(host.as_ptr()), INTERNET_DEFAULT_HTTPS_PORT, 0) });
    if c.0.is_null() {
        return Err(last_error("Couldn't reach the speed test server"));
    }
    Ok((s, c))
}

fn request(c: &H, verb: PCWSTR, path: &str) -> Result<H, ActionError> {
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

fn status(r: &H) -> u32 {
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

/// Downloads `bytes` and returns bits per second (`None` when cancelled).
pub fn download(bytes: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
    let (_s, c) = session()?;
    let r = request(&c, w!("GET"), &format!("/__down?bytes={bytes}"))?;
    unsafe { WinHttpSendRequest(r.0, None, None, 0, 0, 0) }
        .map_err(|e| ActionError::Other(format!("Couldn't reach {HOST}: {}", e.message())))?;
    unsafe { WinHttpReceiveResponse(r.0, std::ptr::null_mut()) }
        .map_err(|e| ActionError::Other(format!("No answer from {HOST}: {}", e.message())))?;
    if status(&r) != 200 {
        return Err(ActionError::Other(format!("{HOST} answered {}", status(&r))));
    }
    let mut buf = vec![0u8; 256 * 1024];
    let mut got = 0u64;
    let mut start: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut n = 0u32;
        unsafe { WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
            .map_err(|e| ActionError::Other(format!("The download stopped: {}", e.message())))?;
        if n == 0 {
            break;
        }
        // Timing starts at the first data, so connecting and the server's first response don't count.
        start.get_or_insert_with(Instant::now);
        got += n as u64;
        progress.fetch_add(n as u64, Ordering::Relaxed);
    }
    let secs = start.map_or(0.0, |s| s.elapsed().as_secs_f64());
    Ok((secs > 0.0).then(|| got as f64 * 8.0 / secs))
}

/// Uploads `bytes` and returns bits per second (`None` when cancelled).
pub fn upload(bytes: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
    let (_s, c) = session()?;
    let r = request(&c, w!("POST"), "/__up")?;
    let len = u32::try_from(bytes).map_err(|_| ActionError::Other("Upload too large.".into()))?;
    unsafe { WinHttpSendRequest(r.0, None, None, 0, len, 0) }
        .map_err(|e| ActionError::Other(format!("Couldn't reach {HOST}: {}", e.message())))?;
    // Not zeros: compressing links would make an all-zero upload look faster than it is.
    let mut chunk = vec![0u8; 256 * 1024];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for b in chunk.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    let start = Instant::now();
    let mut sent = 0u64;
    while sent < bytes {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = (bytes - sent).min(chunk.len() as u64) as u32;
        let mut wrote = 0u32;
        unsafe { WinHttpWriteData(r.0, Some(chunk.as_ptr().cast()), n, &mut wrote) }
            .map_err(|e| ActionError::Other(format!("The upload stopped: {}", e.message())))?;
        sent += wrote as u64;
        progress.fetch_add(wrote as u64, Ordering::Relaxed);
    }
    unsafe { WinHttpReceiveResponse(r.0, std::ptr::null_mut()) }
        .map_err(|e| ActionError::Other(format!("No answer from {HOST}: {}", e.message())))?;
    let secs = start.elapsed().as_secs_f64();
    Ok((secs > 0.0).then(|| sent as f64 * 8.0 / secs))
}
