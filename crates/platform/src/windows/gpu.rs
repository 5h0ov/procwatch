//! GPUs and NPUs: adapters from DXCore, utilisation and memory (overall and per process) from the
//! GPU performance counters Task Manager uses. No vendor library needed; NVML adds extras on top.
use super::pdh::Query;
use procwatch_core::hardware::{Gpu, GpuKind, PciAddress, ProcessGpu};
use procwatch_core::model::Pid;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Wdk::Graphics::Direct3D::{
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, D3DKMT_ADAPTERADDRESS, D3DKMT_CLOSEADAPTER,
    D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, KMTQAITYPE_ADAPTERADDRESS,
};
use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::DXCore::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

/// NPUs advertise generic ML support instead of graphics (DXCORE_ADAPTER_ATTRIBUTE_D3D12_GENERIC_ML).
const ATTRIBUTE_GENERIC_ML: GUID = GUID::from_u128(0xb71b0d41_1088_422f_a27c_0250b7d3a988);
/// DXCoreAdapterState::AdapterTemperatureCelsius (newer SDKs; checked with IsQueryStateSupported).
const STATE_TEMPERATURE: DXCoreAdapterState = DXCoreAdapterState(6);
/// Adapters rarely change; re-enumerate occasionally to catch hot-plug and driver resets.
const REFRESH_ADAPTERS: Duration = Duration::from_secs(30);

/// One parsed counter instance, e.g. `pid_1036_luid_0x00000000_0x00011b59_phys_0_eng_0_engtype_3d`.
#[derive(Debug, PartialEq, Eq)]
pub struct Instance<'a> {
    pub pid: Option<Pid>,
    /// `0x00000000_0x00011b59`, the same form `luid_key` produces.
    pub luid: String,
    pub engine: Option<u32>,
    pub engtype: Option<&'a str>,
}

pub fn parse_instance(name: &str) -> Option<Instance<'_>> {
    let pid = match name.strip_prefix("pid_") {
        Some(rest) => Some(rest.split('_').next()?.parse().ok()?),
        None => None,
    };
    let at = name.find("luid_")? + "luid_".len();
    // "0x" + 8 hex + "_0x" + 8 hex; lowercased because PDH sometimes reports uppercase hex.
    let luid = name.get(at..at + 21)?.to_ascii_lowercase();
    if !luid.starts_with("0x") || luid.as_bytes().get(10) != Some(&b'_') {
        return None;
    }
    let engine = name.find("_eng_").and_then(|i| name[i + 5..].split('_').next()?.parse().ok());
    let engtype = name.find("_engtype_").map(|i| &name[i + 9..]);
    Some(Instance { pid, luid, engine, engtype })
}

pub fn luid_key(l: LUID) -> String {
    format!("0x{:08x}_0x{:08x}", l.HighPart as u32, l.LowPart)
}

/// Engine type as Task Manager names it.
pub fn engine_label(t: &str) -> String {
    match t.to_ascii_lowercase().as_str() {
        "" => "Other".into(),
        "3d" => "3D".into(),
        "videodecode" => "Video Decode".into(),
        "videoencode" => "Video Encode".into(),
        "videoprocessing" => "Video Processing".into(),
        "legacyoverlay" => "Legacy Overlay".into(),
        other => {
            let mut c = other.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        }
    }
}

struct Adapter {
    gpu: Gpu,
    dx: IDXCoreAdapter,
    temp_supported: bool,
    /// Its device in Windows' device list, for its power state (see `gpu_power`).
    device: Option<String>,
}

pub struct GpuReader {
    adapters: Vec<Adapter>,
    listed_at: Option<Instant>,
    counters: Option<Query>,
    /// Set when a GPU comes or goes (a driver installing or updating removes and re-adds it), so
    /// the list refreshes at once instead of at the next timed listing.
    changed: super::devnotify::Watch,
}

// SAFETY: DXCore adapter objects are free-threaded COM objects; the reader is used by one thread.
unsafe impl Send for GpuReader {}

const ENGINE: usize = 0;
const PROC_DEDICATED: usize = 1;
const PROC_SHARED: usize = 2;
const ADAPTER_DEDICATED: usize = 3;
const ADAPTER_SHARED: usize = 4;

impl GpuReader {
    pub fn new() -> Self {
        let counters = Query::open(&[
            r"\GPU Engine(*)\Utilization Percentage",
            r"\GPU Process Memory(*)\Dedicated Usage",
            r"\GPU Process Memory(*)\Shared Usage",
            r"\GPU Adapter Memory(*)\Dedicated Usage",
            r"\GPU Adapter Memory(*)\Shared Usage",
        ]);
        let changed = super::devnotify::Watch::new(super::devnotify::DISPLAY_ADAPTER);
        Self { adapters: Vec::new(), listed_at: None, counters, changed }
    }

    /// GPUs, per-process use, and whether per-process use was actually read this tick.
    pub fn sample(&mut self) -> (Vec<Gpu>, Vec<ProcessGpu>, bool) {
        if self.changed.take() || self.listed_at.is_none_or(|t| t.elapsed() >= REFRESH_ADAPTERS) {
            self.adapters = list_adapters();
            self.listed_at = Some(Instant::now());
        }
        let mut gpus: Vec<Gpu> = self.adapters.iter().map(|a| a.gpu.clone()).collect();
        let by_luid: HashMap<String, usize> = gpus.iter().enumerate().map(|(i, g)| (g.id.clone(), i)).collect();
        let mut per_process: HashMap<(Pid, usize), ProcessGpu> = HashMap::new();
        let mut usage_read = false;

        if let Some(q) = self.counters.as_ref().filter(|q| q.collect()) {
            // Engine instance → total use by all processes; then busiest instance per engine type.
            let mut instance_use: HashMap<(usize, u32, String), f64> = HashMap::new();
            let engine_items = q.read(ENGINE);
            // Empty means the read failed or raced with instances changing; leave usage unknown.
            usage_read = !engine_items.is_empty();
            for (name, v) in engine_items {
                let Some(inst) = parse_instance(&name) else { continue };
                let Some(&gi) = by_luid.get(&inst.luid) else { continue };
                let engtype = engine_label(inst.engtype.unwrap_or(""));
                *instance_use.entry((gi, inst.engine.unwrap_or(0), engtype.clone())).or_default() += v;
                if let Some(pid) = inst.pid {
                    let e = per_process.entry((pid, gi)).or_insert(ProcessGpu {
                        pid,
                        gpu_index: gpus[gi].index,
                        gpu_id: gpus[gi].id.clone(),
                        ..Default::default()
                    });
                    // A process's GPU use is its busiest engine, as in Task Manager, which also
                    // names that engine ("GPU engine" column).
                    let pct = v.min(100.0) as f32;
                    if pct > e.percent || e.engine.is_empty() {
                        e.percent = pct.max(e.percent);
                        e.engine = engtype.clone();
                    }
                }
            }
            let mut engines: Vec<HashMap<String, f32>> = vec![HashMap::new(); gpus.len()];
            for ((gi, _, engtype), v) in instance_use {
                let e = engines[gi].entry(engtype).or_default();
                *e = e.max(v.min(100.0) as f32);
            }
            for (gi, map) in engines.into_iter().enumerate() {
                let mut list: Vec<(String, f32)> = map.into_iter().collect();
                list.sort_by(|a, b| a.0.cmp(&b.0));
                // Only GPUs that reported engines get a value; others stay "–", not 0%.
                if !list.is_empty() {
                    gpus[gi].busy_percent = Some(list.iter().map(|e| e.1).fold(0.0, f32::max));
                }
                gpus[gi].engines = list;
            }
            for (field, ix) in [(PROC_DEDICATED, true), (PROC_SHARED, false)] {
                for (name, v) in q.read(field) {
                    let Some(inst) = parse_instance(&name) else { continue };
                    let (Some(pid), Some(&gi)) = (inst.pid, by_luid.get(&inst.luid)) else { continue };
                    let e = per_process.entry((pid, gi)).or_insert(ProcessGpu {
                        pid,
                        gpu_index: gpus[gi].index,
                        gpu_id: gpus[gi].id.clone(),
                        ..Default::default()
                    });
                    if ix {
                        e.dedicated += v as u64
                    } else {
                        e.shared += v as u64
                    }
                }
            }
            for (field, dedicated) in [(ADAPTER_DEDICATED, true), (ADAPTER_SHARED, false)] {
                for (name, v) in q.read(field) {
                    let Some(inst) = parse_instance(&name) else { continue };
                    let Some(&gi) = by_luid.get(&inst.luid) else { continue };
                    let slot = if dedicated { &mut gpus[gi].dedicated_used } else { &mut gpus[gi].shared_used };
                    *slot = Some(slot.unwrap_or(0) + v as u64);
                }
            }
        }
        for (a, g) in self.adapters.iter().zip(gpus.iter_mut()) {
            // Switched off (idle laptop GPU): Windows would answer with the last temperature from
            // before, so there's no reading rather than an old one.
            g.powered_off = a.device.as_deref().and_then(super::gpu_power::is_on) == Some(false);
            if a.temp_supported && !g.powered_off {
                g.temp_c = adapter_temperature(&a.dx);
            }
        }
        (gpus, per_process.into_values().collect(), usage_read)
    }
}

fn adapter_temperature(dx: &IDXCoreAdapter) -> Option<f32> {
    let input: u32 = 0; // physical adapter 0
    let mut out: f32 = f32::NAN;
    unsafe {
        dx.QueryState(STATE_TEMPERATURE, 4, Some(&input as *const u32 as *const _), 4, &mut out as *mut f32 as *mut _)
    }
    .ok()?;
    (out.is_finite() && (1.0..150.0).contains(&out)).then_some(out)
}

fn prop<T: Default + Copy>(a: &IDXCoreAdapter, p: DXCoreAdapterProperty) -> Option<T> {
    let mut v = T::default();
    unsafe { a.IsPropertySupported(p) }
        .then(|| unsafe { a.GetProperty(p, std::mem::size_of::<T>(), &mut v as *mut T as *mut _) }.ok())
        .flatten()
        .map(|_| v)
}

fn prop_string(a: &IDXCoreAdapter, p: DXCoreAdapterProperty) -> Option<String> {
    let size = unsafe { a.GetPropertySize(p) }.ok()?;
    let mut buf = vec![0u8; size];
    unsafe { a.GetProperty(p, size, buf.as_mut_ptr() as *mut _) }.ok()?;
    let s = String::from_utf8_lossy(&buf).trim_end_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Where the adapter sits on the PCI bus, from Windows' graphics kernel (the only link between an
/// adapter's LUID and the vendor libraries' own lists).
fn pci_address(luid: LUID) -> Option<PciAddress> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
    let mut at = D3DKMT_ADAPTERADDRESS::default();
    // SAFETY: the buffer is the type and size this query documents; the handle is closed after.
    unsafe {
        D3DKMTOpenAdapterFromLuid(&mut open).ok().ok()?;
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERADDRESS,
            pPrivateDriverData: (&raw mut at).cast(),
            PrivateDriverDataSize: std::mem::size_of_val(&at) as u32,
        };
        let read = D3DKMTQueryAdapterInfo(&mut query);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        read.ok().ok()?;
    }
    // A device that isn't on the PCI bus answers with all ones.
    (at.BusNumber != u32::MAX).then_some(PciAddress {
        bus: at.BusNumber,
        device: at.DeviceNumber,
        function: at.FunctionNumber,
    })
}

/// Order of graphics adapters as DXGI enumerates them, which is how Task Manager numbers GPU 0, 1, ...
fn dxgi_order() -> Vec<String> {
    let Ok(f) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    (0..)
        .map_while(|i| unsafe { f.EnumAdapters1(i) }.ok())
        .filter_map(|a| unsafe { a.GetDesc1() }.ok())
        .map(|d| luid_key(d.AdapterLuid))
        .collect()
}

fn list_adapters() -> Vec<Adapter> {
    let Ok(factory) = (unsafe { DXCoreCreateAdapterFactory::<IDXCoreAdapterFactory>() }) else { return Vec::new() };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for attr in [
        DXCORE_ADAPTER_ATTRIBUTE_D3D12_GRAPHICS,
        DXCORE_ADAPTER_ATTRIBUTE_D3D11_GRAPHICS, // GPUs too old for Direct3D 12
        DXCORE_ADAPTER_ATTRIBUTE_D3D12_CORE_COMPUTE,
        ATTRIBUTE_GENERIC_ML,
    ] {
        let Ok(list) = (unsafe { factory.CreateAdapterList::<IDXCoreAdapterList>(&[attr]) }) else { continue };
        for i in 0..unsafe { list.GetAdapterCount() } {
            let Ok(a) = (unsafe { list.GetAdapter::<IDXCoreAdapter>(i) }) else { continue };
            if !prop::<u8>(&a, IsHardware).is_some_and(|h| h != 0) {
                continue; // Microsoft Basic Render Driver and other software adapters
            }
            let Some(luid) = prop::<LUID>(&a, InstanceLuid) else { continue };
            let id = luid_key(luid);
            if !seen.insert(id.clone()) {
                continue;
            }
            let graphics = [DXCORE_ADAPTER_ATTRIBUTE_D3D12_GRAPHICS, DXCORE_ADAPTER_ATTRIBUTE_D3D11_GRAPHICS]
                .iter()
                .any(|attr| unsafe { a.IsAttributeSupported(attr) });
            let kind = match (graphics, prop::<u8>(&a, IsIntegrated)) {
                (false, _) => GpuKind::Npu,
                (true, Some(i)) if i != 0 => GpuKind::Integrated,
                (true, Some(_)) => GpuKind::Discrete,
                (true, None) => GpuKind::Other,
            };
            let driver = prop::<u64>(&a, DriverVersion)
                .map(|v| format!("{}.{}.{}.{}", v >> 48, (v >> 32) & 0xffff, (v >> 16) & 0xffff, v & 0xffff));
            let temp_supported = unsafe { a.IsQueryStateSupported(STATE_TEMPERATURE) };
            let pci = pci_address(luid);
            let device = prop::<DXCoreHardwareID>(&a, HardwareID)
                .and_then(|h| super::gpu_power::device_for(h.vendorID, h.deviceID, h.subSysID, pci));
            out.push(Adapter {
                gpu: Gpu {
                    id,
                    name: prop_string(&a, DriverDescription).unwrap_or_else(|| "Unknown adapter".into()),
                    kind,
                    pci,
                    dedicated_total: prop::<u64>(&a, DedicatedAdapterMemory),
                    shared_total: prop::<u64>(&a, SharedSystemMemory),
                    driver,
                    ..Default::default()
                },
                dx: a,
                temp_supported,
                device,
            });
        }
    }
    // GPU n follows DXGI order; NPUs are numbered on their own.
    let order = dxgi_order();
    out.sort_by_key(|a| (a.gpu.kind == GpuKind::Npu, order.iter().position(|l| *l == a.gpu.id).unwrap_or(usize::MAX)));
    let (mut g, mut n) = (0, 0);
    for a in &mut out {
        if a.gpu.kind == GpuKind::Npu {
            a.gpu.index = n;
            n += 1;
        } else {
            a.gpu.index = g;
            g += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // GPU Engine counter names pack pid, adapter LUID and engine into one string; catches a field
    // read from the wrong position.
    #[test]
    fn parses_engine_instance() {
        let i = parse_instance("pid_1036_luid_0x00000000_0x00011b59_phys_0_eng_0_engtype_3d").unwrap();
        assert_eq!(
            i,
            Instance { pid: Some(1036), luid: "0x00000000_0x00011b59".into(), engine: Some(0), engtype: Some("3d") }
        );
        assert_eq!(engine_label("3d"), "3D");
    }

    // Some drivers leave the engine type blank; catches those instances being dropped (and their
    // usage lost) instead of counted as "Other".
    #[test]
    fn empty_engtype_kept_as_other() {
        let i = parse_instance("pid_1036_luid_0x00000000_0x00011b59_phys_0_eng_11_engtype_").unwrap();
        assert_eq!(i.engtype, Some(""));
        assert_eq!(engine_label(""), "Other");
    }

    // Adapter-wide memory counters have no pid part; catches them being rejected as malformed.
    #[test]
    fn adapter_memory_instance_has_no_pid() {
        let i = parse_instance("luid_0x00000000_0x00011b59_phys_0").unwrap();
        assert_eq!((i.pid, i.luid.as_str()), (None, "0x00000000_0x00011b59"));
    }

    // PDH reports some LUIDs in uppercase hex while adapters are keyed in lowercase; catches that
    // usage never matching its adapter.
    #[test]
    fn uppercase_hex_luid_matches_adapter() {
        let i = parse_instance("pid_4_luid_0x00000000_0x00011B59_phys_0_eng_0_engtype_3D").unwrap();
        assert_eq!(i.luid, luid_key(LUID { LowPart: 0x11b59, HighPart: 0 }));
    }

    // Catches a truncated or odd counter name being half-parsed into a bogus pid or adapter.
    #[test]
    fn garbage_instance_ignored() {
        assert!(parse_instance("_Total").is_none());
        assert!(parse_instance("pid_abc_luid_0x0").is_none());
        assert!(parse_instance("pid_12_luid_0x123").is_none());
    }
}
