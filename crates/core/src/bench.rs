//! Benchmarks: CPU (single and multi-core), disk (sequential write and read) and the history of
//! results. Scores are versioned: compare only within the same `SCORE_VERSION`.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use std::time::{Duration, Instant};

/// Bump when the workload or scaling changes; older scores aren't comparable.
pub const SCORE_VERSION: u32 = 1;

/// How long each CPU run lasts. Long enough to reach boost clocks and average out noise.
pub const CPU_RUN: Duration = Duration::from_secs(5);

/// One unit of CPU work: integer hashing, a little floating point and memory-dependent branches,
/// on a working set that fits in L1/L2 (what most everyday code looks like). The result is used,
/// so the compiler can't remove it.
fn work_unit(state: &mut [u64; 64], seed: u64) -> u64 {
    let mut x = seed | 1;
    let mut acc = 0.0f64;
    for i in 0..512 {
        // xorshift64*
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let r = x.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let slot = (r >> 58) as usize;
        state[slot] = state[slot].rotate_left((r & 63) as u32) ^ r;
        if state[slot] & 1 == 0 {
            acc += (r as f64).sqrt() * 1e-9;
        } else {
            acc -= ((i as f64) + 1.0).ln();
        }
    }
    x ^ acc.to_bits() ^ state[(x & 63) as usize]
}

/// Units per second on one thread for `dur`, until `cancel`.
fn run_thread(dur: Duration, cancel: &AtomicBool, done: &AtomicU64) -> u64 {
    let mut state = [0u64; 64];
    for (i, s) in state.iter_mut().enumerate() {
        *s = (i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    let start = Instant::now();
    let mut n = 0u64;
    let mut sink = 0u64;
    while start.elapsed() < dur && !cancel.load(Ordering::Relaxed) {
        for _ in 0..64 {
            sink ^= work_unit(&mut state, n);
            n += 1;
        }
        done.fetch_add(64, Ordering::Relaxed);
    }
    std::hint::black_box(sink);
    n
}

/// Units per second scaled so the reference machine (a 12-thread hybrid Intel laptop, plugged in) scores
/// about 1000 single-core.
const CPU_SCALE: f64 = 1.0 / 262.5;

/// Single-core score.
pub fn cpu_single(cancel: &AtomicBool, progress: &AtomicU64) -> Option<f64> {
    let t = Instant::now();
    let n = run_thread(CPU_RUN, cancel, progress);
    (!cancel.load(Ordering::Relaxed)).then(|| n as f64 / t.elapsed().as_secs_f64() * CPU_SCALE)
}

/// Multi-core score: one thread per logical CPU, summed.
pub fn cpu_multi(cancel: &AtomicBool, progress: &AtomicU64) -> Option<f64> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let t = Instant::now();
    let total: u64 = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads).map(|_| s.spawn(|| run_thread(CPU_RUN, cancel, progress))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or(0)).sum()
    });
    (!cancel.load(Ordering::Relaxed)).then(|| total as f64 / t.elapsed().as_secs_f64() * CPU_SCALE)
}

/// Sequential disk speed in bytes per second.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiskResult {
    pub write_bps: f64,
    pub read_bps: f64,
}

const CHUNK: usize = 4 << 20;

/// A 4 KB-aligned buffer (unbuffered I/O on Windows needs sector-aligned memory).
struct Aligned {
    ptr: *mut u8,
    layout: std::alloc::Layout,
}

impl Aligned {
    fn new(len: usize) -> Self {
        let layout = std::alloc::Layout::from_size_align(len, 4096).expect("valid layout");
        let ptr = unsafe { std::alloc::alloc(layout) };
        assert!(!ptr.is_null(), "out of memory");
        // Not zeros: some SSDs compress or skip all-zero writes, which would inflate the result.
        let mut x = 0x1234_5678_9ABC_DEF0u64;
        for i in (0..len).step_by(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            unsafe { (ptr.add(i) as *mut u64).write_unaligned(x) };
        }
        Self { ptr, layout }
    }
    fn slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.layout.size()) }
    }
    fn slice_mut(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.layout.size()) }
    }
}

impl Drop for Aligned {
    fn drop(&mut self) {
        unsafe { std::alloc::dealloc(self.ptr, self.layout) };
    }
}

/// The test file's name inside the chosen folder (deleted afterwards, also after a cancel).
pub fn disk_test_file(dir: &Path) -> PathBuf {
    dir.join("procwatch-disk-test.tmp")
}

/// Which half of the disk test a file is opened for (the OS may bypass its cache differently).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Write,
    Read,
}

/// Writes then reads `size` bytes sequentially in `dir`, and deletes the file. `uncached` sets the
/// open options that bypass the OS cache where the OS allows (`procwatch_platform::uncached_io`).
/// `progress` counts bytes.
pub fn disk(
    dir: &Path,
    size: u64,
    cancel: &AtomicBool,
    progress: &AtomicU64,
    uncached: fn(&mut std::fs::OpenOptions, Access),
) -> std::io::Result<Option<DiskResult>> {
    use std::io::{Read, Write};
    let path = disk_test_file(dir);
    let size = size.div_ceil(CHUNK as u64) * CHUNK as u64;
    let mut buf = Aligned::new(CHUNK);
    let result = (|| {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        uncached(&mut opts, Access::Write);
        let mut f = opts.open(&path)?;
        let t = Instant::now();
        let mut written = 0u64;
        while written < size {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            f.write_all(buf.slice())?;
            written += CHUNK as u64;
            progress.fetch_add(CHUNK as u64, Ordering::Relaxed);
        }
        f.sync_all()?;
        let write_bps = written as f64 / t.elapsed().as_secs_f64();
        drop(f);

        let mut opts = std::fs::OpenOptions::new();
        opts.read(true);
        uncached(&mut opts, Access::Read);
        let mut f = opts.open(&path)?;
        let t = Instant::now();
        let mut read = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let n = f.read(buf.slice_mut())?;
            if n == 0 {
                break;
            }
            read += n as u64;
            progress.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(Some(DiskResult { write_bps, read_bps: read as f64 / t.elapsed().as_secs_f64() }))
    })();
    let _ = std::fs::remove_file(&path);
    result
}

/// How long each direction of the internet test runs, unless `Transfer`'s limit comes first.
pub const TRANSFER_RUN: Duration = Duration::from_secs(5);
/// Connections start slowly and speed up; what arrives before this isn't measured.
const TRANSFER_WARM_UP: Duration = Duration::from_secs(1);

/// Measures an internet transfer shared by several connections: runs for `TRANSFER_RUN` or until
/// `limit` bytes, whichever is first, and leaves out the start, while the connections are still
/// speeding up. A fixed amount of data is over before a fast line reaches its speed.
pub struct Transfer {
    limit: u64,
    bytes: u64,
    start: Option<Instant>,
    /// When measuring began, and the bytes already moved by then.
    warm: Option<(Instant, u64)>,
    last: Option<Instant>,
}

impl Transfer {
    pub fn new(limit: u64) -> Self {
        Self { limit, bytes: 0, start: None, warm: None, last: None }
    }

    /// Counts `n` more bytes that finished moving at `now`. False when the test is over.
    pub fn add(&mut self, n: u64, now: Instant) -> bool {
        let start = *self.start.get_or_insert(now);
        self.bytes += n;
        self.last = Some(now);
        let ran = now.saturating_duration_since(start);
        // A very fast line reaches the limit within the warm-up time: measure its last three quarters.
        if self.warm.is_none() && (ran >= TRANSFER_WARM_UP || self.bytes >= self.limit / 4) {
            self.warm = Some((now, self.bytes));
        }
        ran < TRANSFER_RUN && self.bytes < self.limit
    }

    /// How far along the test is, 0 to 1.
    pub fn done(&self) -> f64 {
        let ran = match (self.start, self.last) {
            (Some(a), Some(b)) => b.saturating_duration_since(a).as_secs_f64(),
            _ => 0.0,
        };
        (ran / TRANSFER_RUN.as_secs_f64()).max(self.bytes as f64 / self.limit as f64).min(1.0)
    }

    /// Bits per second once up to speed; `None` when too little moved to tell.
    pub fn bits_per_second(&self) -> Option<f64> {
        let (from, before) = self.warm?;
        let secs = self.last?.saturating_duration_since(from).as_secs_f64();
        (secs > 0.0 && self.bytes > before).then(|| (self.bytes - before) as f64 * 8.0 / secs)
    }
}

/// Reference values for the overall score: the same reference laptop (plugged in; disk = an
/// external USB SSD) scores 1000.
pub const REF_CPU_SINGLE: f64 = 1000.0;
pub const REF_CPU_MULTI: f64 = 6400.0;
pub const REF_DISK_WRITE: f64 = 0.9e9;
pub const REF_DISK_READ: f64 = 1.0e9;

/// Overall score: geometric mean of the four results relative to the reference, times 1000.
/// Geometric so no single result dominates.
pub fn overall(single: f64, multi: f64, disk: DiskResult) -> f64 {
    let ratios = [
        single / REF_CPU_SINGLE,
        multi / REF_CPU_MULTI,
        disk.write_bps / REF_DISK_WRITE,
        disk.read_bps / REF_DISK_READ,
    ];
    let mean_ln = ratios.iter().map(|r| r.max(1e-9).ln()).sum::<f64>() / ratios.len() as f64;
    1000.0 * mean_ln.exp()
}

/// One saved result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// "YYYY-MM-DD HH:MM" local.
    pub when: String,
    pub kind: Kind,
    pub score_version: u32,
    /// "Single 1032 · Multi 7210", "Write 1.4 GB/s · Read 2.6 GB/s", ...
    pub summary: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Cpu,
    Disk,
    Internet,
    Overall,
}

/// Benchmark history, saved as one JSON file.
#[derive(Default, Serialize, Deserialize)]
pub struct History {
    pub entries: Vec<Entry>,
}

impl History {
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(t) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches an arithmetic mean (or a wrong reference) sneaking into the overall score: one very
    // fast result would then dominate.
    #[test]
    fn overall_is_1000_at_the_reference_and_balanced() {
        let r = DiskResult { write_bps: REF_DISK_WRITE, read_bps: REF_DISK_READ };
        assert!((overall(REF_CPU_SINGLE, REF_CPU_MULTI, r) - 1000.0).abs() < 1e-6);
        // Twice as fast in everything: twice the score. One result 16x faster: only 2x (geometric).
        let r2 = DiskResult { write_bps: 2.0 * REF_DISK_WRITE, read_bps: 2.0 * REF_DISK_READ };
        assert!((overall(2.0 * REF_CPU_SINGLE, 2.0 * REF_CPU_MULTI, r2) - 2000.0).abs() < 1e-6);
        assert!((overall(16.0 * REF_CPU_SINGLE, REF_CPU_MULTI, r) - 2000.0).abs() < 1e-6);
    }

    // The test read low on fast lines: it moved 25 MB and counted the slow start, which on a fast
    // line is most of it. Also catches a slow line being made to move the whole limit.
    #[test]
    fn transfer_leaves_out_the_slow_start() {
        // `rate(ms)` bytes each millisecond until the test ends: speed in Mbps, and bytes moved.
        let run = |limit: u64, rate: fn(u64) -> u64| {
            let (mut t, start) = (Transfer::new(limit), Instant::now());
            let mut ms = 0;
            while t.add(rate(ms), start + Duration::from_millis(ms)) {
                ms += 1;
            }
            (t.bits_per_second().unwrap() / 1e6, t.bytes)
        };
        // 400 Mbps after a second at a tenth of that.
        let (mbps, _) = run(250_000_000, |ms| if ms < 1000 { 5_000 } else { 50_000 });
        assert!((mbps - 400.0).abs() < 1.0, "{mbps}");
        // 8 Gbps after a slow 50 ms: at the limit long before a second is up.
        let (mbps, _) = run(250_000_000, |ms| if ms < 50 { 100_000 } else { 1_000_000 });
        assert!((mbps - 8000.0).abs() < 50.0, "{mbps}");
        // 8 Mbps: stops on time, after about 5 MB.
        let (mbps, bytes) = run(250_000_000, |_| 1_000);
        assert!((mbps - 8.0).abs() < 0.1 && bytes < 6_000_000, "{mbps} {bytes}");
    }

    // A cancelled (or finished) run must not leave a gigabyte file behind.
    #[test]
    fn disk_test_cleans_up_even_when_cancelled() {
        let dir = std::env::temp_dir();
        let cancel = AtomicBool::new(true);
        let cached = |_: &mut std::fs::OpenOptions, _: Access| {};
        let r = disk(&dir, 64 << 20, &cancel, &AtomicU64::new(0), cached).unwrap();
        assert!(r.is_none());
        assert!(!disk_test_file(&dir).exists());
        let r = disk(&dir, 16 << 20, &AtomicBool::new(false), &AtomicU64::new(0), cached).unwrap().unwrap();
        assert!(r.write_bps > 0.0 && r.read_bps > 0.0);
        assert!(!disk_test_file(&dir).exists());
    }
}
