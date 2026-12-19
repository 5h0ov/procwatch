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

    /// Fills power, clocks and fan for NVIDIA GPUs, matched by name in order. Leaves fields that
    /// Windows already provided (like temperature) alone unless they're missing.
    pub fn fill(&self, gpus: &mut [Gpu]) {
        let Ok(count) = self.nvml.device_count() else { return };
        let mut nvidia: Vec<&mut Gpu> = gpus.iter_mut().filter(|g| g.name.contains("NVIDIA")).collect();
        // NVML orders by PCI bus, Windows by its own order, so pairing is only certain with one
        // NVIDIA GPU. With several, leave the extras empty rather than show another card's numbers.
        // (Matching by PCI address would lift this.)
        if count != 1 || nvidia.len() != 1 {
            return;
        }
        for i in 0..count {
            let Ok(d) = self.nvml.device_by_index(i) else { continue };
            let Some(g) = nvidia.pop() else { return };
            // Switched off: asking would wake it (costing battery) just to read an idle card.
            if g.powered_off {
                continue;
            }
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
