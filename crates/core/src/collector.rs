//! Background thread that samples the OS and publishes immutable snapshots for the UI.
use crate::history::SystemHistory;
use crate::model::Snapshot;
use crate::power::{attribute_gpu_power, attribute_power, GpuPower, IdleBaseline};
use crate::rates::RateTracker;
use crate::roles::RoleCache;
use crate::source::{HardwareSource, PowerSource, ProcessSource, SystemSource};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Longest single sleep, so stop requests and interval changes are noticed quickly.
const SLEEP_SLICE: Duration = Duration::from_millis(25);
/// Gap between the first two samples at startup, so the first snapshot shown already has rates.
const PRIME: Duration = Duration::from_millis(100);

pub struct Collector {
    snapshot: Arc<RwLock<Arc<Snapshot>>>,
    history: Arc<Mutex<SystemHistory>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Collector {
    /// `make_sources` runs on the collector thread, so slow setup (vendor libraries, driver
    /// services) never delays the first frame. `interval_ms` can be changed at any time; `on_update`
    /// runs after each published snapshot (the app passes egui's `request_repaint`).
    pub fn spawn(
        make_sources: impl FnOnce() -> Sources + Send + 'static,
        interval_ms: Arc<AtomicU64>,
        on_update: Box<dyn Fn(&Snapshot) + Send>,
    ) -> Collector {
        let snapshot = Arc::new(RwLock::new(Arc::new(Snapshot::empty())));
        let history = Arc::new(Mutex::new(SystemHistory::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (snap, hist, stop_flag) = (snapshot.clone(), history.clone(), stop.clone());

        let thread = std::thread::Builder::new()
            .name("procwatch-collector".into())
            .spawn(move || {
                let Sources { mut processes, mut system, mut power, mut hardware, cpu_idle_w } = make_sources();
                let mut rates = RateTracker::new();
                let mut roles = RoleCache::default();
                // Last ~10 minutes of package readings (fewer at slower refresh rates: fine).
                let mut idle = IdleBaseline::seeded(600, cpu_idle_w);
                // The same for each GPU, by id.
                let mut gpu_idle: std::collections::HashMap<String, IdleBaseline> = std::collections::HashMap::new();
                let mut logged_error = false;
                let mut primed = false;
                while !stop_flag.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    let sys = system.sample();
                    let mut pow = power.sample();
                    // The package includes integrated graphics (RAPL PP1). That part is split by
                    // GPU use below, so the CPU split gets the package without it; otherwise the
                    // iGPU's watts would be counted twice.
                    let cpu_w = pow.package_w.map(|p| (p - pow.igpu_w.unwrap_or(0.0)).max(0.0));
                    if let Some(w) = cpu_w {
                        idle.push(w);
                    }
                    pow.idle_w = cpu_w.and(idle.watts());
                    match (processes.sample(), sys) {
                        (Ok(samples), Ok(sys)) => {
                            logged_error = false;
                            let (mut rows, cycles) = rates.update(&samples, started, sys.logical_cpus);
                            if !primed {
                                primed = true;
                                std::thread::sleep(PRIME);
                                continue;
                            }
                            let watts = attribute_power(cpu_w, pow.idle_w, &cycles);
                            let mut hw = hardware.sample();
                            // The CPU power sensor measures integrated graphics separately (RAPL PP1).
                            for g in &mut hw.gpus {
                                if g.kind == crate::hardware::GpuKind::Integrated && g.power_w.is_none() {
                                    g.power_w = pow.igpu_w;
                                }
                            }
                            for g in &mut hw.gpus {
                                if let Some(w) = g.power_w {
                                    let b = gpu_idle.entry(g.id.clone()).or_insert_with(|| IdleBaseline::new(600));
                                    b.push(w);
                                    g.idle_power_w = b.watts();
                                }
                            }
                            let gpu_watts = attribute_gpu_power(
                                &hw.gpus
                                    .iter()
                                    .map(|g| GpuPower { id: &g.id, power_w: g.power_w, idle_w: g.idle_power_w })
                                    .collect::<Vec<_>>(),
                                &hw.per_process_gpu,
                            );
                            let gpu = per_process_gpu(&hw);
                            for r in &mut rows {
                                // CPU share plus any GPU share. A GPU share alone (no CPU sensor) still counts.
                                let gpu_w = gpu_watts.get(&r.pid).copied();
                                r.power_watts = match (watts.get(&r.pid).copied().flatten(), gpu_w) {
                                    (Some(c), g) => Some(c + g.unwrap_or(0.0)),
                                    (None, g) => g,
                                };
                                r.role = roles.get(r.pid, r.start_time, &r.name, r.cmdline.as_deref());
                                if let Some((pct, memory, engine)) = gpu.get(&r.pid) {
                                    (r.gpu_percent, r.gpu_memory) = (Some(*pct), Some(*memory));
                                    r.gpu_engine = Some(engine.clone());
                                } else if hw.gpu_usage_read {
                                    // GPUs are readable and this process isn't using one.
                                    (r.gpu_percent, r.gpu_memory) = (Some(0.0), Some(0));
                                }
                            }
                            let live: std::collections::HashSet<(u32, Option<u64>)> =
                                rows.iter().map(|r| (r.pid, r.start_time)).collect();
                            roles.keep(|pid, start| live.contains(&(pid, start)));
                            {
                                let mut h = hist.lock().unwrap();
                                h.cpu.push(sys.cpu_busy_percent);
                                h.mem_used.push(sys.mem_used);
                                h.package_w.push(pow.package_w);
                                h.devices.push_all(device_series(&sys, &pow, &hw), started);
                            }
                            let s =
                                Snapshot { taken_at: started, system: sys, power: pow, hardware: hw, processes: rows };
                            let s = Arc::new(s);
                            *snap.write().unwrap() = s.clone();
                            // Runs here, on the collector thread, so per-snapshot bookkeeping (energy,
                            // app history) continues while the window is hidden in the tray.
                            on_update(&s);
                        }
                        (Err(e), _) | (_, Err(e)) => {
                            // Keep showing the last good snapshot.
                            if !logged_error {
                                eprintln!("procwatch: sampling failed: {e:#}");
                                logged_error = true;
                            }
                        }
                    }
                    loop {
                        if stop_flag.load(Ordering::Relaxed) {
                            return;
                        }
                        let interval = Duration::from_millis(interval_ms.load(Ordering::Relaxed).max(1));
                        let elapsed = started.elapsed();
                        if elapsed >= interval {
                            break;
                        }
                        std::thread::sleep((interval - elapsed).min(SLEEP_SLICE));
                    }
                }
            })
            .expect("spawn collector thread");

        Collector { snapshot, history, stop, thread: Some(thread) }
    }

    /// The latest snapshot. Cheap: clones an `Arc`.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.read().unwrap().clone()
    }

    pub fn history(&self) -> SystemHistory {
        self.history.lock().unwrap().clone()
    }

    /// Runs `f` with the history without copying it.
    pub fn with_history<R>(&self, f: impl FnOnce(&SystemHistory) -> R) -> R {
        f(&self.history.lock().unwrap())
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Collector {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Everything the collector samples. Each OS provides its own implementations.
pub struct Sources {
    pub processes: Box<dyn ProcessSource>,
    pub system: Box<dyn SystemSource>,
    pub power: Box<dyn PowerSource>,
    pub hardware: Box<dyn HardwareSource>,
    /// CPU idle draw learned in an earlier run (`Settings::cpu_idle_w`).
    pub cpu_idle_w: Option<f32>,
}

/// Per PID: the busiest GPU's % (like Task Manager; summing GPUs could pass 100%) and memory summed.
fn per_process_gpu(
    hw: &crate::hardware::HardwareSample,
) -> std::collections::HashMap<crate::model::Pid, (f32, u64, String)> {
    let mut out = std::collections::HashMap::new();
    for g in &hw.per_process_gpu {
        let kind = hw.gpus.iter().find(|x| x.id == g.gpu_id).map(|x| x.kind).unwrap_or_default();
        let e = out.entry(g.pid).or_insert((0.0f32, 0u64, String::new()));
        // The busiest GPU wins, and names the engine ("GPU 1 - 3D", Task Manager's GPU engine).
        if g.percent > e.0 || e.2.is_empty() {
            e.0 = e.0.max(g.percent);
            e.2 = format!("GPU {} - {}", g.gpu_index, g.engine);
        }
        e.1 += kind.memory(Some(g.dedicated), Some(g.shared)).unwrap_or(0);
    }
    out
}

/// Values charted on the hardware pages, by series name. Names are documented here because the
/// pages look them up: `cpu/total`, `mem/used`, `mem/commit`, `power/package`, `power/cores`, `power/igpu`, `power/total`, `power/idle`, `cpu/<i>`, `cpu/<i>/mhz`, `cpu/temp`, `gpu:<id>/busy`, `gpu:<id>/<engine>`,
/// `gpu:<id>/memory`, `gpu:<id>/temp`, `gpu:<id>/power`, `disk:<id>/read`, `disk:<id>/write`,
/// `disk:<id>/active`, `nic:<id>/send`, `nic:<id>/recv`, `battery/rate`, `battery/percent`, `sensor:<id>`.
fn device_series(
    sys: &crate::model::SystemSample,
    pow: &crate::model::PowerSample,
    hw: &crate::hardware::HardwareSample,
) -> Vec<(String, Option<f32>)> {
    let mut v = Vec::with_capacity(64);
    v.push(("cpu/total".into(), Some(sys.cpu_busy_percent)));
    v.push(("power/package".into(), pow.package_w));
    v.push(("power/cores".into(), pow.cores_w));
    v.push(("power/igpu".into(), pow.igpu_w));
    let (total, idle) = crate::power::system_totals(pow, &hw.gpus);
    v.push(("power/total".into(), total));
    v.push(("power/idle".into(), idle));
    v.push(("mem/used".into(), Some(sys.mem_used as f32)));
    v.push(("mem/commit".into(), Some(sys.mem_commit as f32)));
    for (i, p) in sys.per_cpu_percent.iter().enumerate() {
        v.push((format!("cpu/{i}"), Some(*p)));
    }
    for (i, c) in hw.cpu.cores.iter().enumerate() {
        v.push((format!("cpu/{i}/mhz"), c.mhz.map(|m| m as f32)));
    }
    v.push(("cpu/temp".into(), hw.cpu.package_temp_c));
    for g in &hw.gpus {
        v.push((format!("gpu:{}/busy", g.id), g.busy_percent));
        for (name, pct) in &g.engines {
            v.push((format!("gpu:{}/{name}", g.id), Some(*pct)));
        }
        v.push((format!("gpu:{}/memory", g.id), g.memory_used().map(|b| b as f32)));
        v.push((format!("gpu:{}/temp", g.id), g.temp_c));
        v.push((format!("gpu:{}/power", g.id), g.power_w));
    }
    for d in &hw.disks {
        v.push((format!("disk:{}/read", d.id), d.read_bps.map(|x| x as f32)));
        v.push((format!("disk:{}/write", d.id), d.write_bps.map(|x| x as f32)));
        v.push((format!("disk:{}/active", d.id), d.active_percent));
    }
    for n in &hw.nics {
        v.push((format!("nic:{}/send", n.id), n.send_bps.map(|x| x as f32)));
        v.push((format!("nic:{}/recv", n.id), n.recv_bps.map(|x| x as f32)));
    }
    if let Some(b) = &hw.battery {
        v.push(("battery/rate".into(), b.rate_w));
        v.push(("battery/percent".into(), b.percent));
    }
    for s in &hw.sensors {
        v.push((format!("sensor:{}", s.id), s.value));
    }
    v
}
