//! Turns cumulative OS counters into per-second rates.
use crate::model::{Pid, ProcessRow, ProcessSample};
use std::collections::HashMap;
use std::time::Instant;

struct Prev {
    start_time: Option<u64>,
    cpu_time: Option<u64>,
    cycles: Option<u64>,
    io: Option<u64>,
    read: Option<u64>,
    write: Option<u64>,
    sent: Option<u64>,
    recv: Option<u64>,
}

#[derive(Default)]
pub struct RateTracker {
    prev: HashMap<Pid, Prev>,
    last: Option<Instant>,
    /// The previous update's time in Unix ms, to compare with process start times.
    last_unix_ms: Option<u64>,
}

/// A process that started after the previous update: everything it has used so far was used in
/// this interval, so its counters are measured from zero. Not the network counters: they are kept
/// by PID, not by process, so a PID reused within one interval can still carry the ended
/// process's bytes; a new process's network rate starts with its second reading instead.
const FROM_ZERO: Prev = Prev {
    start_time: None,
    cpu_time: Some(0),
    cycles: Some(0),
    io: Some(0),
    read: Some(0),
    write: Some(0),
    sent: None,
    recv: None,
};

/// Now in Unix ms, the unit process start times come in.
fn unix_ms_now() -> Option<u64> {
    let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(unix.as_millis() as u64)
}

/// How long ago a process started, from its `start_time` (Unix ms). `None` if the clock is
/// behind it.
pub fn process_age(start_time: u64) -> Option<std::time::Duration> {
    unix_ms_now()?.checked_sub(start_time).map(std::time::Duration::from_millis)
}

impl RateTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns one row per sample, plus `(pid, cycles used since last update)` for processes
    /// seen in both updates (used to split power). A process that started since the last update
    /// counts everything it has used so far. Otherwise the first sighting of a process (one that
    /// couldn't be read before), a reused PID (different start time) or a counter that went
    /// backwards gives `None` rates, never a spike.
    pub fn update(
        &mut self,
        samples: &[ProcessSample],
        now: Instant,
        logical_cpus: u32,
    ) -> (Vec<ProcessRow>, Vec<(Pid, u64)>) {
        let since = self.last_unix_ms;
        self.last_unix_ms = unix_ms_now();
        self.update_since(samples, now, logical_cpus, since)
    }

    /// `update`, with the previous update's time (Unix ms) given (so tests needn't depend on the clock).
    pub fn update_since(
        &mut self,
        samples: &[ProcessSample],
        now: Instant,
        logical_cpus: u32,
        since: Option<u64>,
    ) -> (Vec<ProcessRow>, Vec<(Pid, u64)>) {
        let wall = self.last.map(|l| now.saturating_duration_since(l).as_secs_f64()).filter(|w| *w > 0.0);
        let cpus = logical_cpus.max(1) as f64;
        let mut rows = Vec::with_capacity(samples.len());
        let mut cycles = Vec::new();
        let mut next = HashMap::with_capacity(samples.len());
        for s in samples {
            let io = match (s.disk_read_bytes, s.disk_write_bytes) {
                (Some(r), Some(w)) => Some(r + w),
                (r, w) => r.or(w),
            };
            // Seen last time, or started since: the CPU a process used in its first moments (often
            // its busiest, and all of a short-lived helper's) would otherwise go uncounted.
            let new_since = |st: u64| since.is_some_and(|t| st >= t);
            let prev = self
                .prev
                .get(&s.pid)
                .filter(|p| p.start_time == s.start_time)
                .or_else(|| s.start_time.filter(|&st| new_since(st)).map(|_| &FROM_ZERO));
            let (mut cpu_percent, mut disk_bps, mut read_bps, mut write_bps) = (None, None, None, None);
            let (mut send_bps, mut recv_bps) = (None, None);
            if let (Some(p), Some(wall)) = (prev, wall) {
                if let Some(d) = delta(p.cpu_time, s.cpu_time_100ns) {
                    let secs = d as f64 / 1e7;
                    cpu_percent = Some(((secs / (wall * cpus)) * 100.0).clamp(0.0, 100.0) as f32);
                }
                disk_bps = delta(p.io, io).map(|d| d as f64 / wall);
                read_bps = delta(p.read, s.disk_read_bytes).map(|d| d as f64 / wall);
                write_bps = delta(p.write, s.disk_write_bytes).map(|d| d as f64 / wall);
                send_bps = delta(p.sent, s.net_sent_bytes).map(|d| d as f64 / wall);
                recv_bps = delta(p.recv, s.net_recv_bytes).map(|d| d as f64 / wall);
                if let Some(d) = delta(p.cycles, s.cpu_cycles) {
                    cycles.push((s.pid, d));
                }
            }
            next.insert(
                s.pid,
                Prev {
                    start_time: s.start_time,
                    cpu_time: s.cpu_time_100ns,
                    cycles: s.cpu_cycles,
                    io,
                    read: s.disk_read_bytes,
                    write: s.disk_write_bytes,
                    sent: s.net_sent_bytes,
                    recv: s.net_recv_bytes,
                },
            );
            rows.push(ProcessRow {
                pid: s.pid,
                parent: s.parent,
                name: s.name.clone(),
                role: None,
                private_bytes: s.private_bytes,
                commit_bytes: s.commit_bytes,
                cpu_percent,
                power_watts: None,
                disk_bps,
                disk_read_bps: read_bps,
                disk_write_bps: write_bps,
                threads: s.threads,
                handles: s.handles,
                exe_path: s.exe_path.clone(),
                cmdline: s.cmdline.clone(),
                start_time: s.start_time,
                cpu_time_100ns: s.cpu_time_100ns,
                status: s.status,
                details: s.details.clone(),
                working_set: s.working_set,
                peak_working_set: s.peak_working_set,
                paged_pool: s.paged_pool,
                nonpaged_pool: s.nonpaged_pool,
                page_faults: s.page_faults,
                read_ops: s.read_ops,
                write_ops: s.write_ops,
                base_priority: s.base_priority,
                session_id: s.session_id,
                gpu_percent: None,
                gpu_engine: None,
                gpu_dedicated: None,
                gpu_shared: None,
                net_bps: send_bps.zip(recv_bps).map(|(s, r)| s + r),
                net_send_bps: send_bps,
                net_recv_bps: recv_bps,
            });
        }
        self.prev = next;
        self.last = Some(now);
        (rows, cycles)
    }
}

fn delta(old: Option<u64>, new: Option<u64>) -> Option<u64> {
    match (old, new) {
        (Some(o), Some(n)) if n >= o => Some(n - o),
        _ => None,
    }
}

/// Per-second rates for named cumulative counters (network bytes and similar). The first reading
/// and any counter that went backwards (device reset) give `None`.
#[derive(Default)]
pub struct CounterRates {
    last: HashMap<String, (u64, Instant)>,
}

impl CounterRates {
    pub fn rate(&mut self, id: &str, value: u64, now: Instant) -> Option<f64> {
        let prev = self.last.insert(id.to_string(), (value, now));
        let (old, at) = prev?;
        let secs = now.saturating_duration_since(at).as_secs_f64();
        (value >= old && secs > 0.0).then(|| (value - old) as f64 / secs)
    }

    /// Forgets counters not seen in `keep`.
    pub fn retain(&mut self, keep: &[&str]) {
        self.last.retain(|k, _| keep.contains(&k.as_str()));
    }
}
