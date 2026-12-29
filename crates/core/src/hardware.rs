//! Hardware the machine has, as the hardware pages and cards show it.
use crate::model::Pid;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct HardwareSample {
    /// The hardware readers have started (they set up on their own thread, which can take a
    /// second or more). Until then every list is empty because nothing was read yet, not because
    /// the device is missing, and pages say "reading", never "not present".
    pub ready: bool,
    pub cpu: CpuInfo,
    pub gpus: Vec<Gpu>,
    pub disks: Vec<Disk>,
    pub nics: Vec<Nic>,
    pub battery: Option<Battery>,
    pub sensors: Vec<Sensor>,
    pub per_process_gpu: Vec<ProcessGpu>,
    /// True when per-process GPU usage was actually read this tick. Without it, processes not in
    /// `per_process_gpu` are unknown ("–"), not idle (0%).
    pub gpu_usage_read: bool,
    /// This PC can report fan speeds, but only to an administrator (Sensors offers a restart).
    pub fans_need_admin: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct CpuInfo {
    pub name: String,
    /// One entry per logical CPU, in OS order.
    pub cores: Vec<CoreInfo>,
    pub package_temp_c: Option<f32>,
    pub base_mhz: Option<u32>,
    pub sockets: u32,
    pub physical_cores: u32,
    /// L1, L2, L3 sizes in KB (total across the package).
    pub cache_kb: [Option<u32>; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct CoreInfo {
    /// On hybrid CPUs, a higher class is a performance core. Equal everywhere on non-hybrid CPUs.
    pub efficiency_class: u8,
    pub mhz: Option<u32>,
}

impl CpuInfo {
    /// True when the CPU mixes performance and efficiency cores.
    pub fn is_hybrid(&self) -> bool {
        let mut classes = self.cores.iter().map(|c| c.efficiency_class);
        let first = classes.next();
        classes.any(|c| Some(c) != first)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum GpuKind {
    Integrated,
    Discrete,
    Npu,
    #[default]
    Other,
}

impl GpuKind {
    /// The memory that counts as in use on this kind of GPU. A graphics card has its own; what it
    /// borrows from main memory is overflow. An integrated GPU or NPU has little or none of its own
    /// and works from main memory, so there both parts count.
    pub fn memory(self, dedicated: Option<u64>, shared: Option<u64>) -> Option<u64> {
        match (self, dedicated, shared) {
            (GpuKind::Integrated | GpuKind::Npu, Some(d), Some(s)) => Some(d + s),
            (GpuKind::Integrated | GpuKind::Npu, None, s) => s,
            (_, d, _) => d,
        }
    }
}

/// Where a device sits on the PCI bus. Tells two cards of the same model apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciAddress {
    pub bus: u32,
    pub device: u32,
    pub function: u32,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Gpu {
    /// Adapter LUID as hex. Stable while the machine runs; used to key histories and saved cards.
    pub id: String,
    /// Task Manager's number: "GPU 0", "GPU 1" (NPUs are numbered separately: "NPU 0").
    pub index: u32,
    pub name: String,
    pub kind: GpuKind,
    /// Used to match this GPU with the same one in its vendor's library.
    pub pci: Option<PciAddress>,
    /// Engine type ("3D", "Copy", "VideoDecode", ...) → % of its busiest instance.
    pub engines: Vec<(String, f32)>,
    /// Busiest engine, which is what Task Manager shows as the GPU's utilisation.
    pub busy_percent: Option<f32>,
    pub dedicated_used: Option<u64>,
    pub dedicated_total: Option<u64>,
    pub shared_used: Option<u64>,
    pub shared_total: Option<u64>,
    pub temp_c: Option<f32>,
    /// Switched off to save power (an idle laptop graphics card): readings like the temperature
    /// aren't available, and pages say so instead of showing an old value.
    pub powered_off: bool,
    pub power_w: Option<f32>,
    /// This GPU's idle draw, learned by the collector; power above it is credited to processes.
    pub idle_power_w: Option<f32>,
    pub core_mhz: Option<u32>,
    pub mem_mhz: Option<u32>,
    pub fan_percent: Option<u32>,
    pub driver: Option<String>,
}

impl Gpu {
    pub fn memory_used(&self) -> Option<u64> {
        self.kind.memory(self.dedicated_used, self.shared_used)
    }

    pub fn memory_total(&self) -> Option<u64> {
        self.kind.memory(self.dedicated_total, self.shared_total)
    }

    pub fn label(&self) -> String {
        match self.kind {
            GpuKind::Npu => format!("NPU {}", self.index),
            _ => format!("GPU {}", self.index),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct ProcessGpu {
    pub pid: Pid,
    pub gpu_index: u32,
    /// The adapter's `Gpu::id`. Use this to match, not `gpu_index`: NPUs are numbered separately.
    pub gpu_id: String,
    pub percent: f32,
    /// The engine behind `percent` (its busiest), as Task Manager names it: "3D", "Video Decode".
    pub engine: String,
    pub dedicated: u64,
    pub shared: u64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    pub id: String,
    pub name: String,
    pub read_bps: Option<f64>,
    pub write_bps: Option<f64>,
    pub active_percent: Option<f32>,
    pub capacity: Option<u64>,
    /// "SSD" or "HDD": whether the drive pays a seek penalty (has spinning platters).
    pub media: Option<&'static str>,
    /// How the drive is attached: "NVMe", "SATA", "USB", "SD"…
    pub bus: Option<&'static str>,
    /// The drive's firmware revision as it reports it.
    pub firmware: Option<String>,
    /// The drive can be unplugged while the PC runs (USB, SD, Thunderbolt drives), as opposed to
    /// one built in. Not the same as removable media (a card in a reader, a disc).
    pub external: Option<bool>,
    /// Sum of the sizes of the formatted volumes on this disk (a volume spanning disks counts its share).
    pub formatted: Option<u64>,
    /// Holds the volume the running OS was started from.
    pub system_disk: Option<bool>,
    /// Holds a swap/page file the OS is using now.
    pub page_file: Option<bool>,
    /// Average time a read or write took over the last tick, in milliseconds.
    pub response_ms: Option<f32>,
    /// The drive's own temperature sensor, °C.
    pub temp_c: Option<f32>,
    /// How much of its rated write life the drive says it has used, % (an SSD's wear; can pass
    /// 100 on a drive still working past its rating).
    pub life_used_percent: Option<u8>,
    /// Everything ever written to the drive, bytes, by its own count.
    pub written_bytes: Option<u64>,
    /// Hours the drive has been powered on, by its own count.
    pub power_on_hours: Option<u64>,
    /// Why a USB drive has no health reading, when it hasn't.
    pub health_gap: Option<HealthGap>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HealthGap {
    /// It can be read, by an administrator.
    NeedsAdmin,
    /// The drive's USB chip doesn't pass it on, or in a way procwatch doesn't know.
    NotOverUsb,
}

impl HealthGap {
    pub fn label(self) -> &'static str {
        match self {
            HealthGap::NeedsAdmin => "Needs administrator",
            HealthGap::NotOverUsb => "Not reported over USB",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Nic {
    pub id: String,
    pub name: String,
    pub send_bps: Option<f64>,
    pub recv_bps: Option<f64>,
    pub link_bps: Option<u64>,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Battery {
    pub percent: Option<f32>,
    pub charging: Option<bool>,
    /// Positive while charging, negative while discharging.
    pub rate_w: Option<f32>,
    pub full_wh: Option<f32>,
    pub design_wh: Option<f32>,
    pub minutes_left: Option<u32>,
    /// A UPS (backup power unit) that the OS lists as a battery, not a battery in the PC: pages
    /// call it "UPS", and it says nothing about this PC's own power.
    pub ups: bool,
}

/// Sensor ids of the fans that cool the CPU and the (discrete) GPU, whatever reader found them,
/// so the CPU and GPU pages can show their own fan.
pub const FAN_CPU: &str = "fan:cpu";
pub const FAN_GPU: &str = "fan:gpu";

impl HardwareSample {
    /// A sensor's current reading by id.
    pub fn sensor(&self, id: &str) -> Option<f32> {
        self.sensors.iter().find(|s| s.id == id).and_then(|s| s.value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorKind {
    TemperatureC,
    Watts,
    Mhz,
    Percent,
    Rpm,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sensor {
    pub id: String,
    pub label: String,
    /// Where the number comes from, shown in the Sensors page ("ACPI", "Intel Dynamic Tuning", "NVML").
    pub source: &'static str,
    pub kind: SensorKind,
    pub value: Option<f32>,
    /// The top of this reading's range, when the hardware says what it is (a fan's fastest speed
    /// from the firmware's fan curve). Without it, dials learn the fastest seen.
    pub max: Option<f32>,
    /// What this reader's number is, when that's not obvious from the kind, shown when hovering
    /// it. Set by the reader, so it only describes readings that come from that source (one
    /// laptop's firmware reports a fan's set speed in steps; another sensor may count real RPM).
    pub note: Option<&'static str>,
}

/// The memory sticks, as Task Manager's Memory page describes them. Fixed until a reboot.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MemoryHardware {
    /// Physically installed RAM ("32.0 GB"), including what the firmware and devices keep back.
    pub installed: Option<u64>,
    /// "DDR4", "LPDDR5", ...
    pub kind: Option<&'static str>,
    /// MT/s: the speed the sticks are set to run at, falling back to their rated speed.
    pub speed_mts: Option<u32>,
    pub slots_used: Option<u32>,
    pub slots_total: Option<u32>,
    /// "DIMM", "SODIMM", ...
    pub form_factor: Option<&'static str>,
}

/// Reads the memory sticks out of a raw SMBIOS table (the structures, without Windows' 8-byte
/// RawSMBIOSData header). Every field is checked against the structure's own length: SMBIOS 2.x
/// firmware writes shorter structures without the extended size and speed fields.
pub fn parse_smbios_memory(table: &[u8]) -> MemoryHardware {
    let u16_at = |s: &[u8], o: usize| s.get(o..o + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |s: &[u8], o: usize| s.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut out = MemoryHardware::default();
    let (mut slots, mut devices, mut used) = (0u32, 0u32, 0u32);
    let mut i = 0;
    while i + 4 <= table.len() {
        let (ty, len) = (table[i], table[i + 1] as usize);
        if len < 4 || i + len > table.len() {
            break;
        }
        let s = &table[i..i + len];
        match ty {
            // Physical Memory Array used as system memory (not cache or video memory).
            16 if s.get(5) == Some(&3) => slots += u16_at(s, 0x0D).unwrap_or(0) as u32,
            17 => {
                devices += 1;
                let size = match u16_at(s, 0x0C) {
                    Some(0x7FFF) => u32_at(s, 0x1C).map(|mb| mb as u64 & 0x7FFF_FFFF),
                    Some(0xFFFF) | Some(0) | None => None,
                    Some(v) if v & 0x8000 != 0 => Some(((v & 0x7FFF) as u64).div_ceil(1024)),
                    Some(v) => Some(v as u64),
                };
                if size.is_some_and(|mb| mb > 0) {
                    used += 1;
                    out.form_factor = out.form_factor.or_else(|| s.get(0x0E).and_then(|&f| form_factor(f)));
                    out.kind = out.kind.or_else(|| s.get(0x12).and_then(|&t| memory_type(t)));
                    // Task Manager shows the configured speed (what the sticks run at), not the rated one.
                    let speed = |o: usize, ext: usize| match u16_at(s, o) {
                        Some(0xFFFF) => u32_at(s, ext),
                        Some(0) | None => None,
                        Some(v) => Some(v as u32),
                    };
                    if out.speed_mts.is_none() {
                        out.speed_mts = speed(0x20, 0x58).or_else(|| speed(0x15, 0x54)).filter(|&v| v > 0);
                    }
                }
            }
            127 => break,
            _ => {}
        }
        // The strings follow the formatted area and end with two NULs.
        let mut j = i + len;
        while j + 1 < table.len() && !(table[j] == 0 && table[j + 1] == 0) {
            j += 1;
        }
        i = j + 2;
    }
    if devices > 0 {
        out.slots_used = Some(used);
        out.slots_total = Some(if slots > 0 { slots } else { devices });
    }
    out
}

/// SMBIOS form factor codes, in Task Manager's words.
fn form_factor(code: u8) -> Option<&'static str> {
    Some(match code {
        0x03 => "SIMM",
        0x05 => "ZIP",
        0x07 => "SIP",
        0x08 => "DIP",
        0x09 => "DIMM",
        0x0B => "Row of chips",
        0x0C => "RIMM",
        0x0D => "SODIMM",
        0x0E => "SRIMM",
        0x0F => "FB-DIMM",
        0x10 => "Die",
        0x11 => "CAMM",
        _ => return None,
    })
}

/// SMBIOS memory type codes.
fn memory_type(code: u8) -> Option<&'static str> {
    Some(match code {
        0x12 => "DDR",
        0x13 => "DDR2",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // An SMBIOS 2.3 memory device is 0x1B bytes long: no extended size (0x1C) or configured speed
    // (0x20). Reading those offsets anyway would run into the string set or the next structure.
    #[test]
    fn short_smbios_2x_memory_device() {
        let mut t = Vec::new();
        // Type 16: system memory, 4 slots.
        let mut a = vec![16, 0x0F, 0, 0, 3, 3, 3, 0, 0, 0, 0, 0, 0, 4, 0];
        a.extend([0, 0]);
        t.extend(a);
        // Type 17, 0x1B bytes: 8192 MB, DIMM, DDR3, 1600 MT/s; followed by a string ("A").
        let mut d = vec![0u8; 0x1B];
        d[0] = 17;
        d[1] = 0x1B;
        d[0x0C..0x0E].copy_from_slice(&8192u16.to_le_bytes());
        d[0x0E] = 0x09;
        d[0x12] = 0x18;
        d[0x15..0x17].copy_from_slice(&1600u16.to_le_bytes());
        d.extend([b'A', 0xFF, 0xFF, 0, 0]);
        t.extend(d);
        // Type 17 for an empty slot.
        let mut e = vec![0u8; 0x1B];
        e[0] = 17;
        e[1] = 0x1B;
        e.extend([0, 0]);
        t.extend(e);
        t.extend([127, 4, 0, 0, 0, 0]);
        let m = parse_smbios_memory(&t);
        assert_eq!(m.speed_mts, Some(1600));
        assert_eq!((m.slots_used, m.slots_total), (Some(1), Some(4)));
        assert_eq!((m.kind, m.form_factor), (Some("DDR3"), Some("DIMM")));
    }
}
