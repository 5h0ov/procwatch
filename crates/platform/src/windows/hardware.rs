//! Gathers every hardware reader into one `HardwareSource`.
use super::adl::{is_amd, AdlReader};
use super::battery::BatteryReader;
use super::cpu::CpuReader;
use super::disk::DiskReader;
use super::gpu::GpuReader;
use super::ipf::IpfReader;
use super::net::NetReader;
use super::nvml::{is_nvidia, NvmlReader};
use super::thermal::ThermalReader;
use procwatch_core::hardware::{Gpu, GpuKind, HardwareSample, Sensor, SensorKind};
use procwatch_core::source::HardwareSource;

const TEMPS_EVERY: std::time::Duration = std::time::Duration::from_secs(2);
const TEMPS_EVERY_HIDDEN: std::time::Duration = std::time::Duration::from_secs(10);
/// Fans while no page shows them (and the window may be hidden).
const FANS_EVERY_UNSEEN: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a vendor library keeps being asked, and stays loaded, after it was last wanted. Asking
/// stops sooner because it can keep a laptop's card from switching off.
const EXTRAS_READ: std::time::Duration = std::time::Duration::from_secs(10);
const EXTRAS_KEEP: std::time::Duration = std::time::Duration::from_secs(60);
const EXTRAS_RETRY: std::time::Duration = std::time::Duration::from_secs(300);

/// A GPU vendor's library (NVML is ~20 MB), loaded while it's wanted.
struct Extra<T> {
    reader: Option<T>,
    wanted_at: Option<std::time::Instant>,
    /// When to try again after it didn't load, instead of every tick.
    retry_at: Option<std::time::Instant>,
}

impl<T> Default for Extra<T> {
    fn default() -> Self {
        Self { reader: None, wanted_at: None, retry_at: None }
    }
}

impl<T> Extra<T> {
    fn get(&mut self, wanted: bool, load: fn() -> Option<T>) -> Option<&T> {
        let now = std::time::Instant::now();
        if wanted {
            self.wanted_at = Some(now);
            if self.reader.is_none() && self.retry_at.is_none_or(|t| now >= t) {
                self.reader = load();
                self.retry_at = self.reader.is_none().then(|| now + EXTRAS_RETRY);
            }
        }
        let since = now - self.wanted_at?;
        if since >= EXTRAS_KEEP {
            self.reader = None;
        }
        self.reader.as_ref().filter(|_| since < EXTRAS_READ)
    }
}

/// Whether a graphics card's power is read even when no page shows it, so apps' power and the energy
/// totals include it. Always on a desktop; on a laptop only while something uses the card, because
/// asking an idle one would stop it from switching off.
fn counts_power(g: &Gpu, laptop: Option<bool>) -> bool {
    match laptop {
        Some(false) => true,
        Some(true) => g.busy_percent.is_some_and(|b| b >= 1.0),
        None => false,
    }
}

struct WinHardware {
    cpu: CpuReader,
    gpu: Option<GpuReader>,
    nvml: Extra<NvmlReader>,
    adl: Extra<AdlReader>,
    /// Whether this PC runs on a battery; `None` until that's been read.
    laptop: Option<bool>,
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
        nvml: Extra::default(),
        adl: Extra::default(),
        laptop: None,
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
        // Vendor libraries are loaded only for a GPU that's there and on.
        let page = crate::vendor_extras_wanted();
        let laptop = self.laptop;
        let wanted = |g: &Gpu| !g.powered_off && (page || (g.kind == GpuKind::Discrete && counts_power(g, laptop)));
        let nvidia = !disabled("nvml") && gpus.iter().any(|g| is_nvidia(g) && wanted(g));
        let amd = !disabled("adl") && gpus.iter().any(|g| is_amd(g) && wanted(g));
        if let Some(n) = self.nvml.get(nvidia, NvmlReader::new) {
            n.fill(&mut gpus);
        }
        if let Some(a) = self.adl.get(amd, AdlReader::new) {
            a.fill(&mut gpus);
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
        let battery = self.battery.sample(crate::watched());
        self.laptop = Some(battery.as_ref().is_some_and(|b| !b.ups));
        HardwareSample {
            ready: true,
            cpu,
            gpus,
            disks: self.disk.sample(),
            nics: self.net.sample(),
            battery,
            sensors,
            per_process_gpu,
            gpu_usage_read,
            fans_need_admin: self.fans_need_admin,
        }
    }
}
