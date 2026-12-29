//! Data the collector produces and the UI reads.
use std::path::PathBuf;
use std::time::Instant;

pub type Pid = u32;

/// One raw reading of a process from the OS. Cumulative counters only; rates are derived later.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessSample {
    pub pid: Pid,
    pub parent: Option<Pid>,
    pub name: String,
    pub exe_path: Option<PathBuf>,
    pub cmdline: Option<String>,
    /// When the process started, in milliseconds since the Unix epoch (each OS reader converts to
    /// this). `(pid, start_time)` identifies a process across PID reuse.
    pub start_time: Option<u64>,
    pub private_bytes: Option<u64>,
    pub commit_bytes: Option<u64>,
    pub cpu_time_100ns: Option<u64>,
    pub cpu_cycles: Option<u64>,
    pub threads: Option<u32>,
    pub handles: Option<u32>,
    pub disk_read_bytes: Option<u64>,
    pub disk_write_bytes: Option<u64>,
    pub status: Status,
    pub details: ProcessDetails,
    pub working_set: Option<u64>,
    pub peak_working_set: Option<u64>,
    pub paged_pool: Option<u64>,
    pub nonpaged_pool: Option<u64>,
    pub page_faults: Option<u64>,
    pub hard_faults: Option<u64>,
    pub read_ops: Option<u64>,
    pub write_ops: Option<u64>,
    pub base_priority: Option<i32>,
    pub session_id: Option<u32>,
    /// Network payload bytes sent and received since the OS reader started counting (not since
    /// the process started). `None` where per-process network isn't available.
    pub net_sent_bytes: Option<u64>,
    pub net_recv_bytes: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    #[default]
    Running,
    Suspended,
}

/// Facts about a process that don't change while it runs; read once and cached.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessDetails {
    pub user: Option<String>,
    pub elevated: Option<bool>,
    /// "x64", "x86", "ARM64", ...
    pub arch: Option<&'static str>,
    /// The program's own description (e.g. "Windows Command Processor").
    pub description: Option<String>,
}

/// A process as the UI shows it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessRow {
    pub pid: Pid,
    pub parent: Option<Pid>,
    pub name: String,
    pub role: Option<String>,
    pub private_bytes: Option<u64>,
    pub commit_bytes: Option<u64>,
    pub cpu_percent: Option<f32>,
    pub power_watts: Option<f32>,
    pub disk_bps: Option<f64>,
    pub disk_read_bps: Option<f64>,
    pub disk_write_bps: Option<f64>,
    pub threads: Option<u32>,
    pub handles: Option<u32>,
    pub exe_path: Option<PathBuf>,
    pub cmdline: Option<String>,
    /// Unix ms, as `ProcessSample::start_time`.
    pub start_time: Option<u64>,
    pub cpu_time_100ns: Option<u64>,
    pub status: Status,
    pub details: ProcessDetails,
    pub working_set: Option<u64>,
    pub peak_working_set: Option<u64>,
    pub paged_pool: Option<u64>,
    pub nonpaged_pool: Option<u64>,
    pub page_faults: Option<u64>,
    pub read_ops: Option<u64>,
    pub write_ops: Option<u64>,
    pub base_priority: Option<i32>,
    pub session_id: Option<u32>,
    /// Busiest GPU's utilisation for this process (Task Manager's rule; not a sum across GPUs).
    pub gpu_percent: Option<f32>,
    /// Which GPU and engine `gpu_percent` is from, Task Manager's way: "GPU 1 - 3D".
    pub gpu_engine: Option<String>,
    /// GPU memory summed across GPUs (what counts on each: `GpuKind::memory`).
    pub gpu_memory: Option<u64>,
    /// Network bytes per second, sent plus received, and each on its own. `None` where the OS
    /// can't tell (Windows without administrator rights), never a made-up 0.
    pub net_bps: Option<f64>,
    pub net_send_bps: Option<f64>,
    pub net_recv_bps: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct SystemSample {
    pub logical_cpus: u32,
    pub cpu_busy_percent: f32,
    pub per_cpu_percent: Vec<f32>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_commit: u64,
    pub mem_commit_limit: u64,
    /// Task Manager's "Cached": the file cache plus the standby list, ready to hand out.
    pub mem_cached: u64,
    pub mem_paged_pool: u64,
    pub mem_nonpaged_pool: u64,
}

/// Watts from the CPU's power sensor. `None` means the sensor isn't readable.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct PowerSample {
    pub package_w: Option<f32>,
    pub cores_w: Option<f32>,
    pub igpu_w: Option<f32>,
    /// The machine's idle package draw, learned by the collector (`power::IdleBaseline`); package
    /// power above it is what processes are credited with.
    pub idle_w: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub taken_at: Instant,
    pub system: SystemSample,
    pub power: PowerSample,
    pub hardware: crate::hardware::HardwareSample,
    pub processes: Vec<ProcessRow>,
}

impl Snapshot {
    pub fn empty() -> Self {
        Self {
            taken_at: Instant::now(),
            system: SystemSample::default(),
            power: PowerSample::default(),
            hardware: Default::default(),
            processes: Vec::new(),
        }
    }
}
