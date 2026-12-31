//! Internet speed test through WinHTTP (see `http.rs`), against
//! Cloudflare's public speed test (speed.cloudflare.com: no account, no tracking cookies). Runs only
//! when the user clicks Run. Several connections at once, as browsers and other speed tests do: one
//! alone often can't fill a fast line. What's timed is in `procwatch_core::bench::Transfer`.
use super::http::{request, session, status};
use procwatch_core::actions::ActionError;
use procwatch_core::bench::Transfer;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use windows::core::w;
use windows::Win32::Networking::WinHttp::*;

pub const HOST: &str = "speed.cloudflare.com";

const CONNECTIONS: u64 = 4;

/// Runs `connection` on every connection at once and returns bits per second (`None` when
/// cancelled). It reports each piece it moves to the function it's given, and stops when that says no.
fn measure(
    limit: u64,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    connection: impl Fn(&dyn Fn(usize) -> bool) -> Result<(), ActionError> + Sync,
) -> Result<Option<f64>, ActionError> {
    let transfer = Mutex::new(Transfer::new(limit));
    let moved = |n: usize| {
        let mut t = transfer.lock().unwrap();
        let more = t.add(n as u64, Instant::now());
        progress.store((t.done() * crate::speedtest::PROGRESS_FULL as f64) as u64, Ordering::Relaxed);
        more && !cancel.load(Ordering::Relaxed)
    };
    let mut errors: Vec<ActionError> = std::thread::scope(|s| {
        let running: Vec<_> = (0..CONNECTIONS).map(|_| s.spawn(|| connection(&moved))).collect();
        running.into_iter().filter_map(|c| c.join().expect("a speed test connection panicked").err()).collect()
    });
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    // One connection failing leaves the others to fill the line; all of them failing is no result.
    let speed = transfer.into_inner().unwrap().bits_per_second().filter(|_| errors.len() < CONNECTIONS as usize);
    match speed {
        Some(bps) => Ok(Some(bps)),
        None => Err(errors.pop().unwrap_or_else(|| ActionError::Other("Too little data moved to measure.".into()))),
    }
}

/// Downloads for a few seconds, at most about `limit` bytes.
pub fn download(limit: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
    measure(limit, cancel, progress, |moved| {
        let (_s, c) = session(HOST)?;
        let mut buf = vec![0u8; 256 * 1024];
        loop {
            let r = request(&c, w!("GET"), &format!("/__down?bytes={}", limit / CONNECTIONS))?;
            unsafe { WinHttpSendRequest(r.0, None, None, 0, 0, 0) }
                .map_err(|e| ActionError::Other(format!("Couldn't reach {HOST}: {}", e.message())))?;
            answered(&r)?;
            loop {
                let mut n = 0u32;
                unsafe { WinHttpReadData(r.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) }
                    .map_err(|e| ActionError::Other(format!("The download stopped: {}", e.message())))?;
                if n == 0 {
                    break;
                }
                if !moved(n as usize) {
                    return Ok(());
                }
            }
        }
    })
}

/// Uploads for a few seconds, at most about `limit` bytes.
pub fn upload(limit: u64, cancel: &AtomicBool, progress: &AtomicU64) -> Result<Option<f64>, ActionError> {
    // Not zeros: compressing links would make an all-zero upload look faster than it is. Small
    // pieces, so a slow line still reports often.
    let mut chunk = vec![0u8; 64 * 1024];
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    for b in chunk.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    let pieces = (limit / CONNECTIONS).div_ceil(chunk.len() as u64);
    let len = u32::try_from(pieces * chunk.len() as u64).map_err(|_| ActionError::Other("Upload too large.".into()))?;
    measure(limit, cancel, progress, |moved| {
        let (_s, c) = session(HOST)?;
        loop {
            let r = request(&c, w!("POST"), "/__up")?;
            unsafe { WinHttpSendRequest(r.0, None, None, 0, len, 0) }
                .map_err(|e| ActionError::Other(format!("Couldn't reach {HOST}: {}", e.message())))?;
            for _ in 0..pieces {
                let mut wrote = 0u32;
                unsafe { WinHttpWriteData(r.0, Some(chunk.as_ptr().cast()), chunk.len() as u32, &mut wrote) }
                    .map_err(|e| ActionError::Other(format!("The upload stopped: {}", e.message())))?;
                if !moved(wrote as usize) {
                    return Ok(());
                }
            }
            answered(&r)?;
        }
    })
}

/// Waits for the server's answer; anything but "OK" (it refuses too many tests in a row) is an error.
fn answered(r: &super::http::H) -> Result<(), ActionError> {
    unsafe { WinHttpReceiveResponse(r.0, std::ptr::null_mut()) }
        .map_err(|e| ActionError::Other(format!("No answer from {HOST}: {}", e.message())))?;
    match status(r) {
        200 => Ok(()),
        429 => Err(ActionError::Other(format!("{HOST} is refusing more tests for now. Try again later."))),
        code => Err(ActionError::Other(format!("{HOST} answered {code}"))),
    }
}
