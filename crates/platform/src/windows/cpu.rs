//! CPU name, topology (performance vs efficiency cores, caches, sockets) and live per-core clocks.
use super::pdh::Query;
use procwatch_core::hardware::{CoreInfo, CpuInfo};
use windows::core::PCWSTR;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ};
use windows::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationAll};

const RELATION_PROCESSOR_CORE: u32 = 0;
const RELATION_CACHE: u32 = 2;
const RELATION_PROCESSOR_PACKAGE: u32 = 3;

pub struct CpuReader {
    info: CpuInfo,
    freq: Option<Query>,
}

impl CpuReader {
    pub fn new() -> Self {
        Self { info: static_info(), freq: Query::open(&[r"\Processor Information(*)\Actual Frequency"]) }
    }

    pub fn sample(&mut self) -> CpuInfo {
        if let Some(q) = self.freq.as_ref().filter(|q| q.collect()) {
            for (name, mhz) in q.read(0) {
                if let Some(i) = logical_index(&name) {
                    if let Some(c) = self.info.cores.get_mut(i) {
                        c.mhz = Some(mhz.round() as u32);
                    }
                }
            }
        }
        self.info.clone()
    }
}

/// `"0,5"` (processor group 0, CPU 5) → logical CPU 5. Totals like `"_Total"` and `"0,_Total"` → `None`.
pub fn logical_index(instance: &str) -> Option<usize> {
    let (group, n) = instance.split_once(',')?;
    Some(group.parse::<usize>().ok()? * 64 + n.parse::<usize>().ok()?)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn registry_cpu(value: &str, dword: bool) -> Option<(String, u32)> {
    let key = wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let name = wide(value);
    let mut buf = [0u16; 128];
    let mut len = (buf.len() * 2) as u32;
    let flags = if dword { RRF_RT_REG_DWORD } else { RRF_RT_REG_SZ };
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            PCWSTR(name.as_ptr()),
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .ok()
    .ok()?;
    if dword {
        Some((String::new(), buf[0] as u32 | (buf[1] as u32) << 16))
    } else {
        let s = String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]);
        Some((s.trim().to_string(), 0))
    }
}

fn static_info() -> CpuInfo {
    let mut info = CpuInfo {
        name: registry_cpu("ProcessorNameString", false).map(|v| v.0).unwrap_or_else(|| "CPU".into()),
        base_mhz: registry_cpu("~MHz", true).map(|v| v.1),
        ..Default::default()
    };
    let mut len = 0u32;
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationAll, None, &mut len) };
    let mut buf = vec![0u64; len as usize / 8 + 1];
    if unsafe { GetLogicalProcessorInformationEx(RelationAll, Some(buf.as_mut_ptr().cast()), &mut len) }.is_err() {
        return info;
    }
    let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, len as usize) };
    let u32_at = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().unwrap());
    let mut cores: Vec<(usize, u8)> = Vec::new(); // (logical index, efficiency class)
    let mut cache = [0u32; 3];
    let mut off = 0;
    // Each record: Relationship u32, Size u32, then the relationship-specific struct at +8.
    while off + 8 <= bytes.len() {
        let (rel, size) = (u32_at(off), u32_at(off + 4) as usize);
        if size == 0 || off + size > bytes.len() {
            break;
        }
        let r = &bytes[off + 8..off + size];
        match rel {
            RELATION_PROCESSOR_CORE if r.len() >= 32 => {
                info.physical_cores += 1;
                let class = r[1];
                let group_count = u16::from_le_bytes([r[22], r[23]]) as usize;
                // GROUP_AFFINITY array at +24 within the struct: Mask (u64), Group (u16), Reserved[3].
                for g in 0..group_count {
                    let at = 24 + g * 16;
                    if at + 10 > r.len() {
                        break;
                    }
                    let mask = u64::from_le_bytes(r[at..at + 8].try_into().unwrap());
                    let group = u16::from_le_bytes([r[at + 8], r[at + 9]]) as usize;
                    for bit in 0..64 {
                        if mask & (1 << bit) != 0 {
                            cores.push((group * 64 + bit, class));
                        }
                    }
                }
            }
            RELATION_CACHE if r.len() >= 8 => {
                let level = r[0] as usize;
                let kind = u32::from_le_bytes(r[8..12].try_into().unwrap_or([0; 4]));
                // L1 counts data caches only (type 2), like Task Manager.
                if (1..=3).contains(&level) && !(level == 1 && kind != 2) {
                    cache[level - 1] += u32::from_le_bytes(r[4..8].try_into().unwrap()) / 1024;
                }
            }
            RELATION_PROCESSOR_PACKAGE => info.sockets += 1,
            _ => {}
        }
        off += size;
    }
    cores.sort_by_key(|c| c.0);
    info.cores = cores.into_iter().map(|(_, class)| CoreInfo { efficiency_class: class, mhz: None }).collect();
    info.cache_kb = cache.map(|c| (c > 0).then_some(c));
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    // Frequency counters are named "group,index" (64 CPUs per group); catches CPUs in the second
    // group mapping onto the first, and the "_Total" rows being read as a CPU.
    #[test]
    fn frequency_instance_names() {
        assert_eq!(logical_index("0,5"), Some(5));
        assert_eq!(logical_index("1,2"), Some(66));
        assert_eq!(logical_index("_Total"), None);
        assert_eq!(logical_index("0,_Total"), None);
    }
}
