//! Gathers every hardware reader into one `HardwareSource`.
use super::adl::AdlReader;
use super::battery::BatteryReader;
use super::cpu::CpuReader;
use super::disk::DiskReader;
use super::gpu::GpuReader;
use super::ipf::IpfReader;
use super::net::NetReader;
use super::nvml::NvmlReader;
use super::thermal::ThermalReader;
use procwatch_core::hardware::{HardwareSample, Sensor, SensorKind};
use procwatch_core::source::HardwareSource;

const TEMPS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const TEMPS_EVERY_HIDDEN: std::time::Duration = std::time::Duration::from_secs(10);
/// Fans while no page shows them (and the window may be hidden).
const FANS_EVERY_UNSEEN: std::time::Duration = std::time::Duration::from_secs(10);
const EXTRAS_KEEP: std::time::Duration = std::time::Duration::from_secs(60);

struct WinHardware {
    cpu: CpuReader,
    gpu: Option<GpuReader>,
    nvml: Option<NvmlReader>,
    nvml_retry_at: Option<std::time::Instant>,
    adl: Option<AdlReader>,
    adl_retry_at: Option<std::time::Instant>,
    extras_seen: Option<std::time::Instant>,
    ipf: Option<IpfReader>,
    thermal: ThermalReader,
    disk: DiskReader,
    net: NetReader,
    battery: BatteryReader,
    temps_at: Option<std::time::Instant>,
    package_temp: Option<f32>,
    zones: Vec<Sensor>,
    fans: super::fans::FanReader,
    fan_readings: Vec<Sensor>,
    /// When fans were last read; `None` once nothing has wanted them for a while.
    fans_at: Option<std::time::Instant>,
    fans_need_admin: bool,
}

/// `PROCWATCH_DISABLE=nvml,adl,ipf,gpu` turns readers off (diagnosing a misbehaving driver, or memory).
fn disabled(name: &str) -> bool {
    std::env::var("PROCWATCH_DISABLE").is_ok_and(|v| v.split(',').any(|x| x.trim().eq_ignore_ascii_case(name)))
}

pub fn hardware_source() -> Box<dyn HardwareSource> {
    Box::new(WinHardware {
        cpu: CpuReader::new(),
        gpu: (!disabled("gpu")).then(GpuReader::new),
        nvml: None,
        nvml_retry_at: None,
        adl: None,
        adl_retry_at: None,
        extras_seen: None,
        ipf: if disabled("ipf") { None } else { IpfReader::new() },
        thermal: ThermalReader::new(),
        disk: DiskReader::new(),
        net: NetReader::default(),
        battery: BatteryReader::default(),
        temps_at: None,
        package_temp: None,
        zones: Vec::new(),
        fans: super::fans::FanReader::new(),
        fan_readings: Vec::new(),
        fans_at: None,
        fans_need_admin: false,
    })
}

impl HardwareSource for WinHardware {
    fn sample(&mut self) -> HardwareSample {
        let (mut gpus, per_process_gpu, gpu_usage_read) = self.gpu.as_mut().map(|g| g.sample()).unwrap_or_default();
        // NVML (~20 MB) is loaded only while a page that shows its numbers is open, and dropped a
        // minute after the last one closes.
        if crate::vendor_extras_wanted() && !disabled("nvml") {
            self.extras_seen = Some(std::time::Instant::now());
            if self.nvml.is_none() && self.nvml_retry_at.is_none_or(|t| std::time::Instant::now() >= t) {
                self.nvml = NvmlReader::new();
                if self.nvml.is_none() {
                    // No NVIDIA driver: don't try again every tick.
                    self.nvml_retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(300));
                }
            }
        } else if self.extras_seen.is_none_or(|t| t.elapsed() >= EXTRAS_KEEP) {
            self.nvml = None;
        }
        // AMD Radeon: the same, through ADL.
        if crate::vendor_extras_wanted() && !disabled("adl") {
            self.extras_seen = Some(std::time::Instant::now());
            if self.adl.is_none() && self.adl_retry_at.is_none_or(|t| std::time::Instant::now() >= t) {
                self.adl = AdlReader::new();
                if self.adl.is_none() {
                    self.adl_retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(300));
                }
            }
        } else if self.extras_seen.is_none_or(|t| t.elapsed() >= EXTRAS_KEEP) {
            self.adl = None;
        }
        if let Some(a) = &self.adl {
            a.fill(&mut gpus);
        }
        if let Some(n) = &self.nvml {
            n.fill(&mut gpus);
        }
        let mut cpu = self.cpu.sample();
        // Temperatures move slowly and these reads cost ~1 ms each; refresh every 2 s, or every 10 s
        // while the window is hidden (only the charts' history needs them then).
        let every = if crate::watched() { TEMPS_EVERY } else { TEMPS_EVERY_HIDDEN };
        let temps_due = self.temps_at.is_none_or(|t| t.elapsed() >= every);
        if temps_due {
            self.package_temp = self.ipf.as_mut().and_then(|i| i.package_temp_c());
            self.zones = self.thermal.sample();
            self.temps_at = Some(std::time::Instant::now());
        }
        // Fans: with the temperatures while a page shows them, otherwise every 10 s, so their
        // history has no gaps and a fan page opens with a current reading (a firmware query costs
        // a few ms, so not every second when nobody's looking).
        let fans_every = if crate::fans_wanted() { every } else { FANS_EVERY_UNSEEN };
        if !disabled("fans") && self.fans_at.is_none_or(|t| t.elapsed() >= fans_every) {
            (self.fan_readings, self.fans_need_admin) = match self.fans.sample() {
                super::fans::Fans::Read(v) => (v, false),
                super::fans::Fans::NeedsAdmin => (Vec::new(), true),
                super::fans::Fans::Absent => (Vec::new(), false),
            };
            self.fans_at = Some(std::time::Instant::now());
        }
        cpu.package_temp_c = self.package_temp;
        let mut sensors = Vec::new();
        if cpu.package_temp_c.is_some() {
            sensors.push(Sensor {
                id: "ipf:package".into(),
                label: "CPU package".into(),
                source: "Intel Dynamic Tuning",
                kind: SensorKind::TemperatureC,
                value: cpu.package_temp_c,
                max: None,
                note: None,
            });
        }
        sensors.extend(self.zones.iter().cloned());
        sensors.extend(self.fan_readings.iter().cloned());
        HardwareSample {
            ready: true,
            cpu,
            gpus,
            disks: self.disk.sample(),
            nics: self.net.sample(),
            battery: self.battery.sample(crate::watched()),
            sensors,
            per_process_gpu,
            gpu_usage_read,
            fans_need_admin: self.fans_need_admin,
        }
    }
}
