//! Estimated per-process power.
//!
//! No OS or hardware meters each program, so this is an estimate, built the way Kepler does it
//! (with a measured baseline instead of a modelled one):
//!
//! - The CPU package's real power (RAPL) is split into an **idle baseline**, what the machine draws
//!   anyway, and **active** power above it.
//! - Only the active part is shared between processes, by their share of busy CPU cycles.
//! - The baseline is shown on its own ("System idle"), so the rows add up to the real total.
//!
//! Checked with `examples/power_check` (busy threads on chosen cores, A/B rounds): splitting the
//! whole package by share of *all* cycles gave one busy thread a third of the ~6 W it really added;
//! this split gives about the right amount. Cycles on modern CPUs tick at a fixed rate, so they're
//! CPU time at a finer grain, not a measure of clock speed. Performance vs efficiency cores aren't
//! weighted: the OS can't say which core type a process ran on (Windows: not without admin tracing).
use crate::model::Pid;
use std::collections::{HashMap, VecDeque};

/// PID of the OS idle process: never gets watts, and its cycles aren't counted as busy.
pub const IDLE_PID: Pid = 0;

/// The machine's idle draw, learned from recent package readings: a low percentile rather than
/// the minimum, so one odd reading can't drag it down.
pub struct IdleBaseline {
    readings: VecDeque<f32>,
    capacity: usize,
}

/// Which low reading counts as idle (2nd percentile).
const PERCENTILE: f32 = 0.02;

impl IdleBaseline {
    /// Remembers the last `capacity` readings (at a 1 s refresh, 600 = 10 minutes).
    pub fn new(capacity: usize) -> Self {
        Self { readings: VecDeque::with_capacity(capacity), capacity: capacity.max(1) }
    }

    /// Starts from a value learned in an earlier run, weighted as one percentile's worth of readings,
    /// so it counts until newer readings replace it (at most `capacity` readings later).
    pub fn seeded(capacity: usize, watts: Option<f32>) -> Self {
        let mut b = Self::new(capacity);
        if let Some(w) = watts {
            for _ in 0..((capacity as f32 * PERCENTILE).ceil() as usize + 1) {
                b.push(w);
            }
        }
        b
    }

    pub fn push(&mut self, watts: f32) {
        if !watts.is_finite() || watts < 0.0 {
            return;
        }
        if self.readings.len() == self.capacity {
            self.readings.pop_front();
        }
        self.readings.push_back(watts);
    }

    /// `None` until there's a reading.
    pub fn watts(&self) -> Option<f32> {
        if self.readings.is_empty() {
            return None;
        }
        let mut v: Vec<f32> = self.readings.iter().copied().collect();
        v.sort_by(f32::total_cmp);
        Some(v[((v.len() - 1) as f32 * PERCENTILE).round() as usize])
    }
}

/// Splits `package_w` above `idle_w` between processes by their share of busy cycles.
/// No sensor → every process `None`. Nothing busy → every process 0 W. The idle process gets `None`.
pub fn attribute_power(
    package_w: Option<f32>,
    idle_w: Option<f32>,
    cycles: &[(Pid, u64)],
) -> HashMap<Pid, Option<f32>> {
    let active = package_w.map(|p| (p - idle_w.unwrap_or(0.0)).max(0.0));
    let busy: u128 = cycles.iter().filter(|&&(pid, _)| pid != IDLE_PID).map(|&(_, c)| c as u128).sum();
    cycles
        .iter()
        .map(|&(pid, c)| {
            if pid == IDLE_PID {
                return (pid, None);
            }
            let w = active.map(|a| if busy == 0 { 0.0 } else { (a as f64 * c as f64 / busy as f64) as f32 });
            (pid, w)
        })
        .collect()
}

/// One GPU's power for the split: its id, its power reading (any vendor: NVML, ADLX, RAPL for
/// integrated graphics, hwmon on Linux), and its idle baseline.
pub struct GpuPower<'a> {
    pub id: &'a str,
    pub power_w: Option<f32>,
    pub idle_w: Option<f32>,
}

/// Each GPU's power above its idle baseline, shared between processes by their use of that GPU
/// (busiest-engine %, what Task Manager shows per process). Vendor-neutral: it only needs a power
/// reading and per-process usage. A GPU with no power reading contributes nothing.
pub fn attribute_gpu_power(gpus: &[GpuPower], usage: &[crate::hardware::ProcessGpu]) -> HashMap<Pid, f32> {
    let mut out: HashMap<Pid, f32> = HashMap::new();
    for g in gpus {
        let Some(p) = g.power_w else { continue };
        let active = (p - g.idle_w.unwrap_or(0.0)).max(0.0);
        let users: Vec<&crate::hardware::ProcessGpu> =
            usage.iter().filter(|u| u.gpu_id == g.id && u.percent > 0.0).collect();
        let total: f32 = users.iter().map(|u| u.percent).sum();
        if total <= 0.0 {
            continue;
        }
        for u in users {
            *out.entry(u.pid).or_default() += active * u.percent / total;
        }
    }
    out
}

/// What the machine draws in total, and how much of it is idle baseline, from the readings we have:
/// the CPU package (which already includes integrated graphics) plus every other GPU. `None` when
/// nothing is readable.
pub fn system_totals(pow: &crate::model::PowerSample, gpus: &[crate::hardware::Gpu]) -> (Option<f32>, Option<f32>) {
    use crate::hardware::GpuKind;
    let separate = |g: &&crate::hardware::Gpu| g.kind != GpuKind::Integrated;
    let gpu_w: Vec<f32> = gpus.iter().filter(separate).filter_map(|g| g.power_w).collect();
    let total = match (pow.package_w, gpu_w.is_empty()) {
        (None, true) => None,
        (p, _) => Some(p.unwrap_or(0.0) + gpu_w.iter().sum::<f32>()),
    };
    // Every GPU's baseline counts here, integrated too: the CPU baseline excludes its share.
    let gpu_idle: f32 = gpus.iter().filter_map(|g| g.power_w.and(g.idle_power_w)).sum();
    let idle = total.map(|_| pow.idle_w.unwrap_or(0.0) + gpu_idle);
    (total, idle)
}

/// Energy used since procwatch started, per app (process name) and in total, from the power
/// readings at each refresh.
#[derive(Default)]
pub struct EnergyLedger {
    last: Option<std::time::Instant>,
    /// Watt-hours by process name: several processes of one app (browser tabs) add up.
    pub by_app: HashMap<String, f64>,
    pub total_wh: f64,
    pub idle_wh: f64,
}

/// A longer gap between readings is sleep, hibernation or a stalled collector, not usage: skip it
/// rather than count hours of energy that was never used.
const MAX_GAP: std::time::Duration = std::time::Duration::from_secs(10);

impl EnergyLedger {
    /// Adds the interval since the previous snapshot. Call once per new snapshot.
    pub fn add(&mut self, snap: &crate::model::Snapshot) {
        let prev = self.last.replace(snap.taken_at);
        let Some(prev) = prev else { return };
        let dt = snap.taken_at.saturating_duration_since(prev);
        if dt.is_zero() || dt > MAX_GAP {
            return;
        }
        let hours = dt.as_secs_f64() / 3600.0;
        for r in &snap.processes {
            if let Some(w) = r.power_watts.filter(|w| *w > 0.0) {
                *self.by_app.entry(r.name.clone()).or_default() += w as f64 * hours;
            }
        }
        let (total, idle) = system_totals(&snap.power, &snap.hardware.gpus);
        self.total_wh += total.unwrap_or(0.0) as f64 * hours;
        self.idle_wh += idle.unwrap_or(0.0) as f64 * hours;
    }
}
