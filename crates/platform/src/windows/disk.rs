//! Physical disks: throughput, active time and response time from the PhysicalDisk counters; model,
//! firmware, size, type and bus from storage queries that need no access rights (so no admin);
//! formatted size, system disk and page file by mapping drive letters onto disks.
use super::pdh::Query;
use procwatch_core::hardware::{Disk, HealthGap};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
    OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    StorageDeviceProperty, StorageDeviceProtocolSpecificProperty, StorageDeviceSeekPenaltyProperty,
    StorageDeviceTemperatureProperty, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_STORAGE_GET_HOTPLUG_INFO,
    IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_ID,
};
use windows::Win32::System::IO::DeviceIoControl;

const READ: usize = 0;
const WRITE: usize = 1;
const IDLE: usize = 2;
const RESPONSE: usize = 3;
const REFRESH_STATIC: Duration = Duration::from_secs(30);
// Drive temperatures move slowly; one query per disk every few seconds keeps the tick cheap.
const REFRESH_TEMP: Duration = Duration::from_secs(5);
// A direct command to the drive (see `usb_health`), so asked far less often.
const REFRESH_USB: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct Static {
    name: String,
    capacity: Option<u64>,
    media: Option<&'static str>,
    bus: Option<&'static str>,
    firmware: Option<String>,
    external: Option<bool>,
    /// NVMe health log. Changes slowly, so it's read with the rest of the static facts.
    health: Option<Health>,
    /// A USB drive whose health `usb_health` knows how to ask for.
    usb_health: bool,
}

/// From an NVMe drive's health log.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Health {
    life_used: u8,
    written: u64,
    hours: u64,
    temp_c: Option<f32>,
}

/// What the drive letters say about one disk.
#[derive(Clone, Copy, Default)]
struct Placement {
    formatted: u64,
    system: bool,
    page_file: bool,
}

pub struct DiskReader {
    q: Option<Query>,
    info: HashMap<u32, Static>,
    // `None` when drive letters couldn't be mapped at all, so the rows are hidden, not shown as "No".
    placement: Option<HashMap<u32, Placement>>,
    info_at: Option<Instant>,
    temps: HashMap<u32, f32>,
    temps_at: Option<Instant>,
    /// USB drives asked for their health: when, and the answer. A drive that didn't answer isn't
    /// asked again until it's unplugged (which drops it from here).
    usb: HashMap<u32, (Instant, Option<Health>)>,
}

impl DiskReader {
    pub fn new() -> Self {
        let q = Query::open(&[
            r"\PhysicalDisk(*)\Disk Read Bytes/sec",
            r"\PhysicalDisk(*)\Disk Write Bytes/sec",
            r"\PhysicalDisk(*)\% Idle Time",
            // Task Manager's "Average response time" is this counter, in ms.
            r"\PhysicalDisk(*)\Avg. Disk sec/Transfer",
        ]);
        Self {
            q,
            info: HashMap::new(),
            placement: None,
            info_at: None,
            temps: HashMap::new(),
            temps_at: None,
            usb: HashMap::new(),
        }
    }

    pub fn sample(&mut self) -> Vec<Disk> {
        let Some(q) = self.q.as_ref().filter(|q| q.collect()) else { return Vec::new() };
        let mut disks: HashMap<u32, Disk> = HashMap::new();
        // While the window is hidden only the charts' history uses these, so they're read less often
        // (asking the drives for temperatures can take tens of ms); showing the window catches up at once.
        let (every_static, every_temp) =
            if crate::watched() { (REFRESH_STATIC, REFRESH_TEMP) } else { (REFRESH_STATIC * 4, REFRESH_TEMP * 12) };
        let mut refresh = self.info_at.is_none_or(|t| t.elapsed() >= every_static);
        let fields = [READ, WRITE, IDLE, RESPONSE].into_iter();
        for (field, v) in fields.flat_map(|f| q.read(f).into_iter().map(move |x| (f, x))) {
            let (instance, value) = v;
            let Some(n) = disk_number(&instance) else { continue };
            let d = disks.entry(n).or_insert_with(|| Disk { id: format!("disk{n}"), ..Default::default() });
            match field {
                READ => d.read_bps = Some(value),
                WRITE => d.write_bps = Some(value),
                RESPONSE => d.response_ms = Some((value * 1000.0) as f32),
                _ => d.active_percent = Some((100.0 - value).clamp(0.0, 100.0) as f32),
            }
            if d.name.is_empty() {
                let letters = instance.split_once(' ').map(|x| x.1.trim().to_string()).unwrap_or_default();
                d.name = letters;
            }
        }
        // The counters list a drive the moment it's plugged in; read its name and details then too,
        // not at the next timed refresh (a USB drive showed up nameless for up to 30 s).
        refresh |= disks.len() != self.info.len() || disks.keys().any(|n| !self.info.contains_key(n));
        if refresh {
            self.info = disks.keys().map(|&n| (n, static_info(n))).collect();
            self.placement = placement();
            self.info_at = Some(Instant::now());
        }
        if self.temps_at.is_none_or(|t| t.elapsed() >= every_temp) {
            self.temps = disks.keys().filter_map(|&n| Some((n, temperature(n)?))).collect();
            self.temps_at = Some(Instant::now());
        }
        let elevated = crate::caps().elevated;
        let every_usb = if crate::watched() { REFRESH_USB } else { REFRESH_USB * 5 };
        self.usb.retain(|n, _| disks.contains_key(n));
        for (&n, _) in self.info.iter().filter(|(_, s)| elevated && s.usb_health) {
            if self.usb.get(&n).is_none_or(|(at, h)| h.is_some() && at.elapsed() >= every_usb) {
                let health = super::usb_health::read(n).and_then(|log| parse_health(&log));
                self.usb.insert(n, (Instant::now(), health));
            }
        }
        let mut out: Vec<Disk> = disks
            .into_iter()
            .map(|(n, mut d)| {
                if let Some(s) = self.info.get(&n) {
                    // "Disk 0 (C: D:) · Samsung SSD 980" style: model plus the drive letters on it.
                    d.name = if d.name.is_empty() { s.name.clone() } else { format!("{} ({})", s.name, d.name) };
                    d.capacity = s.capacity;
                    d.media = s.media;
                    d.bus = s.bus;
                    d.firmware = s.firmware.clone();
                    d.external = s.external;
                    let usb = self.usb.get(&n).and_then(|u| u.1);
                    if let Some(h) = s.health.or(usb) {
                        (d.life_used_percent, d.written_bytes, d.power_on_hours) =
                            (Some(h.life_used), Some(h.written), Some(h.hours));
                        d.temp_c = h.temp_c;
                    } else if s.bus == Some("USB") {
                        d.health_gap =
                            Some(if s.usb_health && !elevated { HealthGap::NeedsAdmin } else { HealthGap::NotOverUsb });
                    }
                }
                if let Some(map) = &self.placement {
                    // A disk with no lettered volume is still a known answer: 0 formatted, not system.
                    let p = map.get(&n).copied().unwrap_or_default();
                    d.formatted = Some(p.formatted);
                    d.system_disk = Some(p.system);
                    d.page_file = Some(p.page_file);
                }
                // The standard sensor query is asked most often; the health log's reading fills in for
                // drives that don't answer it.
                d.temp_c = self.temps.get(&n).copied().or(d.temp_c);
                d
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }
}

/// PhysicalDisk instances look like `"0 C: D:"`; `"_Total"` is skipped.
pub fn disk_number(instance: &str) -> Option<u32> {
    instance.split(' ').next()?.parse().ok()
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn ioctl(h: HANDLE, code: u32, input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            code,
            Some(input.as_ptr().cast()),
            input.len() as u32,
            Some(out.as_mut_ptr().cast()),
            out.len() as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()?;
    Some(got as usize)
}

/// Opens a disk or volume with zero access rights: enough for these queries, and needs no admin.
fn open(path: &str) -> Option<Handle> {
    open_with(path, 0)
}

/// Opens disk `n` for direct commands (see `usb_health`). Administrators only.
pub(super) fn open_for_commands(n: u32) -> Option<Handle> {
    open_with(&format!(r"\\.\PhysicalDrive{n}"), (GENERIC_READ | GENERIC_WRITE).0)
}

/// The disk number behind a device path (STORAGE_DEVICE_NUMBER: DeviceNumber at 4).
pub(super) fn device_number(path: &str, code: u32) -> Option<u32> {
    let h = open(path)?;
    let mut out = [0u8; 12];
    ioctl(h.0, code, &[], &mut out).filter(|&l| l >= 8)?;
    u32_at(&out, 4)
}

fn open_with(path: &str, access: u32) -> Option<Handle> {
    let path = wide(path);
    let h = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    Some(Handle(h))
}

pub(super) struct Handle(pub(super) HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// STORAGE_PROPERTY_QUERY for a standard (not mask) query of one property.
fn property(prop: STORAGE_PROPERTY_ID) -> [u8; 12] {
    let mut q = [0u8; 12];
    q[..4].copy_from_slice(&prop.0.to_le_bytes());
    q
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|x| u32::from_le_bytes(x.try_into().unwrap()))
}

fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()))
}

/// The NUL-terminated ASCII string a descriptor offset points at; `None` for 0 or past the end.
fn string_at(b: &[u8], off: Option<u32>) -> Option<String> {
    let rest = b.get(off.filter(|&o| o > 0)? as usize..)?;
    let end = rest.iter().position(|&c| c == 0).unwrap_or(rest.len());
    Some(String::from_utf8_lossy(&rest[..end]).trim().to_string()).filter(|s| !s.is_empty())
}

/// STORAGE_BUS_TYPE, named as Device Manager and Task Manager name them.
fn bus_name(t: u32) -> Option<&'static str> {
    Some(match t {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "IEEE 1394",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 | 15 => "Virtual",
        16 => "Storage Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => return None,
    })
}

fn static_info(n: u32) -> Static {
    let mut s = Static {
        name: format!("Disk {n}"),
        capacity: None,
        media: None,
        bus: None,
        firmware: None,
        external: None,
        health: nvme_health(n),
        usb_health: false,
    };
    let Some(h) = open(&format!(r"\\.\PhysicalDrive{n}")) else { return s };
    let mut buf = vec![0u8; 1024];
    // STORAGE_DEVICE_DESCRIPTOR: RemovableMedia at 10, ProductId offset at 16, ProductRevision
    // (the firmware) offset at 20, BusType at 28.
    let mut media_removable = None;
    if let Some(len) = ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &property(StorageDeviceProperty), &mut buf) {
        let b = &buf[..len];
        if let Some(model) = string_at(b, u32_at(b, 16)) {
            s.name = model;
        }
        s.firmware = string_at(b, u32_at(b, 20));
        media_removable = b.get(10).map(|&r| r != 0);
        s.bus = u32_at(b, 28).and_then(bus_name);
        s.usb_health = s.bus == Some("USB") && s.health.is_none() && super::usb_health::supported(n);
    }
    // External: the drive itself can be unplugged. RemovableMedia alone means the media comes out
    // of the drive (an SD card, a disc), so a USB SSD read "No". STORAGE_HOTPLUG_INFO's
    // DeviceHotplug (at 6) is Windows' "can be unplugged" flag; a USB, SD or FireWire bus counts
    // too when a bridge doesn't answer that query.
    let mut hot = [0u8; 8];
    let hotplug = ioctl(h.0, IOCTL_STORAGE_GET_HOTPLUG_INFO, &[], &mut hot).filter(|&l| l >= 7).map(|_| hot[6] != 0);
    let external_bus = s.bus.map(|b| matches!(b, "USB" | "SD" | "MMC" | "IEEE 1394"));
    s.external = match (hotplug, media_removable, external_bus) {
        (None, None, None) => None,
        (h, m, b) => Some(h.unwrap_or(false) || m.unwrap_or(false) || b.unwrap_or(false)),
    };
    // Task Manager's SSD/HDD: DEVICE_SEEK_PENALTY_DESCRIPTOR.IncursSeekPenalty at 8. Many USB
    // bridges don't answer, and then the type is left out rather than guessed.
    let mut out = [0u8; 12];
    if ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &property(StorageDeviceSeekPenaltyProperty), &mut out)
        .is_some_and(|l| l >= 9)
    {
        s.media = Some(if out[8] != 0 { "HDD" } else { "SSD" });
    }
    let mut geo = [0u8; 256];
    if ioctl(h.0, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], &mut geo).is_some_and(|l| l >= 32) {
        // DISK_GEOMETRY_EX: DiskSize (i64) follows the 24-byte DISK_GEOMETRY.
        s.capacity = u64_at(&geo, 24);
    }
    s
}

/// An NVMe drive's health log (log page 2, the one CrystalDiskInfo reads). Readable without administrator rights. `None` for
/// drives that aren't NVMe or USB bridges that don't pass the query on.
fn nvme_health(n: u32) -> Option<Health> {
    let h = open(&format!(r"\\.\PhysicalDrive{n}"))?;
    // STORAGE_PROPERTY_QUERY (PropertyId, QueryType) then STORAGE_PROTOCOL_SPECIFIC_DATA (40 bytes)
    // asking for the 512-byte log right after it.
    const HDR: usize = 8;
    const SPEC: usize = 40;
    let mut buf = vec![0u8; HDR + SPEC + 512];
    buf[0..4].copy_from_slice(&StorageDeviceProtocolSpecificProperty.0.to_le_bytes());
    let put = |b: &mut [u8], at: usize, v: u32| b[HDR + at..HDR + at + 4].copy_from_slice(&v.to_le_bytes());
    put(&mut buf, 0, 3); // ProtocolType: NVMe
    put(&mut buf, 4, 2); // DataType: log page
    put(&mut buf, 8, 2); // the SMART / health information log
    put(&mut buf, 16, SPEC as u32); // where the data starts, from the start of this struct
    put(&mut buf, 20, 512);
    let input = buf.clone();
    let len = ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &input, &mut buf)?;
    // STORAGE_PROTOCOL_DATA_DESCRIPTOR: Version, Size, then the protocol struct whose
    // ProtocolDataOffset (at +16) is counted from that struct's start.
    let off = HDR + u32_at(&buf, HDR + 16)? as usize;
    parse_health(buf.get(off..len.min(off + 512))?)
}

/// The fields shown from an NVMe health log. `None` for an all-zero one: some USB chips answer
/// "fine" without passing the question on, which would read as a brand-new drive.
fn parse_health(log: &[u8]) -> Option<Health> {
    if log.iter().all(|&b| b == 0) {
        return None;
    }
    let life_used = *log.get(5)?;
    // Data units are thousands of 512-byte blocks (the low 8 of their 16 bytes are plenty).
    let written = log.get(48..56).map(|x| u64::from_le_bytes(x.try_into().unwrap()))?.saturating_mul(512_000);
    let hours = log.get(128..136).map(|x| u64::from_le_bytes(x.try_into().unwrap()))?;
    // Kelvin; 0 is "no sensor".
    let kelvin = u16::from_le_bytes([*log.get(1)?, *log.get(2)?]);
    let temp_c = (274..423).contains(&kelvin).then_some(kelvin as f32 - 273.0);
    Some(Health { life_used, written, hours, temp_c })
}

/// The drive's own sensor (STORAGE_TEMPERATURE_DATA_DESCRIPTOR, first TemperatureInfo entry's
/// Temperature at 26). NVMe drives answer with zero access; many USB bridges don't.
fn temperature(n: u32) -> Option<f32> {
    let h = open(&format!(r"\\.\PhysicalDrive{n}"))?;
    let mut out = [0u8; 64];
    let len = ioctl(h.0, IOCTL_STORAGE_QUERY_PROPERTY, &property(StorageDeviceTemperatureProperty), &mut out)?;
    let b = &out[..len];
    let count = b.get(12..14).map(|x| u16::from_le_bytes([x[0], x[1]]))?;
    let t = b.get(26..28).map(|x| i16::from_le_bytes([x[0], x[1]]))?;
    // Out-of-range values are "no reading" sentinels (some drives report 0 or -273).
    (count > 0 && t > 0 && t < 150).then_some(t as f32)
}

/// Which disks a volume's bytes sit on (VOLUME_DISK_EXTENTS: count at 0, then 24-byte DISK_EXTENTs
/// from 8: DiskNumber at 0, ExtentLength at 16).
fn volume_extents(b: &[u8]) -> Vec<(u32, u64)> {
    let count = u32_at(b, 0).unwrap_or(0) as usize;
    (0..count)
        .map_while(|i| {
            let at = 8 + i * 24;
            Some((u32_at(b, at)?, u64_at(b, at + 16)?))
        })
        .collect()
}

/// Splits a volume's formatted size across its disks by how much of it each holds.
fn shares(size: u64, extents: &[(u32, u64)]) -> Vec<(u32, u64)> {
    let total: u64 = extents.iter().map(|e| e.1).sum();
    if total == 0 {
        return Vec::new();
    }
    extents.iter().map(|&(d, len)| (d, (size as u128 * len as u128 / total as u128) as u64)).collect()
}

/// Maps every lettered volume onto its disks. Formatted is the file system's size (what Explorer
/// and Task Manager show), not the partition's.
fn placement() -> Option<HashMap<u32, Placement>> {
    let system = std::env::var("SystemDrive").ok().and_then(|s| s.chars().next()).map(|c| c.to_ascii_uppercase());
    let pages = page_file_letters();
    let mut map: HashMap<u32, Placement> = HashMap::new();
    let mut any = false;
    for v in super::files::volumes() {
        let Some(letter) = v.root.to_string_lossy().chars().next().map(|c| c.to_ascii_uppercase()) else { continue };
        let Some(h) = open(&format!(r"\\.\{letter}:")) else { continue };
        // Room for 32 extents: a volume spread over many disks (Storage Spaces) still fits.
        let mut buf = [0u8; 8 + 24 * 32];
        let Some(len) = ioctl(h.0, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], &mut buf) else { continue };
        let extents = volume_extents(&buf[..len]);
        any |= !extents.is_empty();
        for (disk, share) in shares(v.total, &extents) {
            let p = map.entry(disk).or_default();
            p.formatted += share;
            p.system |= system == Some(letter);
            p.page_file |= pages.contains(&letter);
        }
    }
    any.then_some(map)
}

/// Drive letters of the page files Windows is using now: `ExistingPageFiles` lists them as
/// `\??\C:\pagefile.sys`, readable without admin (the settings may name files not yet created).
fn page_file_letters() -> Vec<char> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_MULTI_SZ};
    let mut buf = [0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management"),
            w!("ExistingPageFiles"),
            RRF_RT_REG_MULTI_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .is_ok();
    if !ok {
        return Vec::new();
    }
    buf[..(len as usize / 2).min(buf.len())]
        .split(|&c| c == 0)
        .filter_map(|s| {
            let s = String::from_utf16_lossy(s);
            let colon = s.find(':')?;
            s[..colon].chars().last().map(|c| c.to_ascii_uppercase())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // PDH names disks "N C: D:" (number, then its drive letters); catches the letters breaking
    // the number parse, and "_Total" being taken as a disk.
    #[test]
    fn disk_instance_names() {
        assert_eq!(disk_number("0 C: D:"), Some(0));
        assert_eq!(disk_number("1"), Some(1));
        assert_eq!(disk_number("_Total"), None);
    }

    // A USB chip that answers "fine" with an empty log would show a worn drive as "100% life left".
    #[test]
    fn empty_health_log_is_no_reading() {
        assert_eq!(super::parse_health(&[0; 512]), None);
        let mut log = [0; 512];
        log[1..3].copy_from_slice(&313u16.to_le_bytes());
        log[5] = 2;
        let h = super::parse_health(&log).unwrap();
        assert_eq!((h.life_used, h.temp_c), (2, Some(40.0)));
    }

    // Bug: a volume spanning two disks (dynamic/Storage Spaces) counted its full size on both,
    // so Formatted could exceed Capacity; and a reply cut short read extents past the buffer.
    #[test]
    fn spanned_volume_splits_by_extent() {
        let mut b = vec![0u8; 8 + 24 * 2];
        b[0] = 2;
        for (i, (disk, len)) in [(0u32, 300u64), (1, 100)].into_iter().enumerate() {
            let at = 8 + i * 24;
            b[at..at + 4].copy_from_slice(&disk.to_le_bytes());
            b[at + 16..at + 24].copy_from_slice(&len.to_le_bytes());
        }
        let ext = volume_extents(&b);
        assert_eq!(shares(400_000, &ext), vec![(0, 300_000), (1, 100_000)]);
        // Count says 2 but only one extent arrived.
        assert_eq!(volume_extents(&b[..8 + 24]).len(), 1);
    }
}
