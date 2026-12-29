//! NVIDIA extras that Windows doesn't expose: GPU power in watts, clocks and fan speed.
//! `nvml.dll` ships with every NVIDIA driver (it's what nvidia-smi uses), so users install nothing.
//! Read-only queries; missing or failing NVML just means these fields stay empty.
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::Nvml;
use procwatch_core::hardware::Gpu;
use std::ffi::OsStr;

pub struct NvmlReader {
    nvml: Nvml,
}

impl NvmlReader {
    /// Loads NVML from the driver's usual location. `None` on machines without an NVIDIA driver.
    pub fn new() -> Option<Self> {
        Self::open(None)
    }

    pub fn open(lib: Option<&OsStr>) -> Option<Self> {
        let nvml = match lib {
            Some(p) => Nvml::builder().lib_path(p).init(),
            None => Nvml::init(),
        };
        match nvml {
            Ok(nvml) => Some(Self { nvml }),
            Err(e) => {
                eprintln!("procwatch: NVIDIA extras unavailable ({e})");
                None
            }
        }
    }

    /// Fills power, clocks and fan for NVIDIA GPUs, matched by where they sit on the PCI bus. Leaves
    /// fields that Windows already provided (like temperature) alone unless they're missing.
    pub fn fill(&self, gpus: &mut [Gpu]) {
        // Switched off: asking would wake it (costing battery) just to read an idle card.
        for g in gpus.iter_mut().filter(|g| is_nvidia(g) && !g.powered_off) {
            let Some(at) = g.pci else { continue };
            // Windows puts the PCI segment (NVML's "domain") above the 8-bit bus number.
            let id = format!("{:08X}:{:02X}:{:02X}.{}", at.bus >> 8, at.bus & 0xff, at.device, at.function);
            let Ok(d) = self.nvml.device_by_pci_bus_id(id) else { continue };
            g.power_w = d.power_usage().ok().map(|mw| mw as f32 / 1000.0);
            g.core_mhz = d.clock_info(Clock::Graphics).ok();
            g.mem_mhz = d.clock_info(Clock::Memory).ok();
            g.fan_percent = d.fan_speed(0).ok();
            if g.temp_c.is_none() {
                g.temp_c = d.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
            }
        }
    }
}

pub fn is_nvidia(g: &Gpu) -> bool {
    g.name.contains("NVIDIA")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Machines without an NVIDIA driver have no nvml.dll; catches that panicking instead of
    // leaving the NVIDIA-only fields empty.
    #[test]
    fn missing_library_is_none_not_a_crash() {
        assert!(NvmlReader::open(Some(OsStr::new(r"C:\does-not-exist\nvml.dll"))).is_none());
    }
}
