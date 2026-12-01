//! Whole-system CPU and memory.
use procwatch_core::hardware::{parse_smbios_memory, MemoryHardware};
use procwatch_core::model::SystemSample;
use procwatch_core::source::SystemSource;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO};

const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(8);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct CpuTimes {
    idle: i64,
    kernel: i64, // includes idle
    user: i64,
    dpc: i64,
    interrupt: i64,
    interrupt_count: u32,
}

struct WinSystem {
    cpus: usize,
    prev: Vec<CpuTimes>,
}

pub fn system_source() -> Box<dyn SystemSource> {
    let mut info = SYSTEM_INFO::default();
    unsafe { GetSystemInfo(&mut info) };
    let cpus = info.dwNumberOfProcessors.max(1) as usize;
    Box::new(WinSystem { cpus, prev: Vec::new() })
}

impl WinSystem {
    fn cpu_times(&self) -> anyhow::Result<Vec<CpuTimes>> {
        let mut v = vec![CpuTimes::default(); self.cpus];
        let mut ret = 0u32;
        unsafe {
            NtQuerySystemInformation(
                SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
                v.as_mut_ptr().cast(),
                (v.len() * std::mem::size_of::<CpuTimes>()) as u32,
                &mut ret,
            )
        }
        .ok()?;
        v.truncate(ret as usize / std::mem::size_of::<CpuTimes>());
        Ok(v)
    }
}

fn busy(prev: &CpuTimes, now: &CpuTimes) -> f32 {
    let total = (now.kernel - prev.kernel) + (now.user - prev.user);
    let idle = now.idle - prev.idle;
    if total <= 0 {
        return 0.0;
    }
    ((1.0 - idle as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
}

impl SystemSource for WinSystem {
    fn sample(&mut self) -> anyhow::Result<SystemSample> {
        let now = self.cpu_times()?;
        let per_cpu: Vec<f32> = if self.prev.len() == now.len() {
            self.prev.iter().zip(&now).map(|(p, n)| busy(p, n)).collect()
        } else {
            vec![0.0; now.len()]
        };
        let sum = |t: &[CpuTimes]| {
            t.iter().fold(CpuTimes::default(), |a, b| CpuTimes {
                idle: a.idle + b.idle,
                kernel: a.kernel + b.kernel,
                user: a.user + b.user,
                ..a
            })
        };
        let total = if self.prev.len() == now.len() { busy(&sum(&self.prev), &sum(&now)) } else { 0.0 };
        self.prev = now;

        let mut mem = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe { GlobalMemoryStatusEx(&mut mem) }?;
        let mut perf = PERFORMANCE_INFORMATION::default();
        unsafe { GetPerformanceInfo(&mut perf, std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32) }?;
        let page = perf.PageSize as u64;

        Ok(SystemSample {
            logical_cpus: per_cpu.len() as u32,
            cpu_busy_percent: total,
            per_cpu_percent: per_cpu,
            mem_total: mem.ullTotalPhys,
            mem_used: mem.ullTotalPhys - mem.ullAvailPhys,
            mem_commit: perf.CommitTotal as u64 * page,
            mem_commit_limit: perf.CommitLimit as u64 * page,
            mem_cached: perf.SystemCache as u64 * page,
            mem_paged_pool: perf.KernelPaged as u64 * page,
            mem_nonpaged_pool: perf.KernelNonpaged as u64 * page,
        })
    }
}

/// The memory sticks from the firmware's SMBIOS table, plus the installed total. No admin needed.
pub fn memory_hardware() -> MemoryHardware {
    use windows::Win32::System::SystemInformation::{GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable, RSMB};
    let mut out = unsafe {
        let len = GetSystemFirmwareTable(RSMB, 0, None);
        let mut buf = vec![0u8; len as usize];
        let got = GetSystemFirmwareTable(RSMB, 0, Some(&mut buf)) as usize;
        // RawSMBIOSData: 8-byte header (calling method, version, length), then the structures.
        match buf.get(4..8).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize) {
            Some(n) if got >= 8 && got <= buf.len() => parse_smbios_memory(&buf[8..(8 + n).min(got)]),
            _ => MemoryHardware::default(),
        }
    };
    let mut kb = 0u64;
    if unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) }.is_ok() && kb > 0 {
        out.installed = Some(kb * 1024);
    }
    out
}
