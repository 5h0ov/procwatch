//! AMD Radeon extras that Windows doesn't expose: GPU power in watts, temperature and clock.
//! `atiadlxx.dll` (AMD Display Library, ADL) ships with every Radeon driver, so users install
//! nothing. Read-only queries; a missing or failing ADL just means these fields stay empty.
//!
//! The structures and constants below follow AMD's ADL SDK headers (MIT licence,
//! github.com/GPUOpen-LibrariesAndSDKs/display-library). AMD's newer ADLX can't be used: its licence
//! doesn't allow shipping derived code as source. Not yet tested on AMD hardware.
use procwatch_core::hardware::Gpu;
use std::ffi::c_void;
use windows::core::{s, w};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const ADL_OK: i32 = 0;
const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;
// ADL_PMLOG_SENSORS (adl_defines.h).
const PMLOG_CLK_GFXCLK: usize = 1;
const PMLOG_TEMPERATURE_EDGE: usize = 8;
const PMLOG_ASIC_POWER: usize = 23;
const PMLOG_BOARD_POWER: usize = 73;
const AMD_VENDOR: i32 = 0x1002;

/// `AdapterInfo` (adl_structures.h), Windows layout.
#[repr(C)]
struct AdapterInfo {
    size: i32,
    adapter_index: i32,
    udid: [u8; ADL_MAX_PATH],
    bus: i32,
    device: i32,
    function: i32,
    vendor_id: i32,
    adapter_name: [u8; ADL_MAX_PATH],
    display_name: [u8; ADL_MAX_PATH],
    present: i32,
    exist: i32,
    driver_path: [u8; ADL_MAX_PATH],
    driver_path_ext: [u8; ADL_MAX_PATH],
    pnp_string: [u8; ADL_MAX_PATH],
    os_display_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SingleSensorData {
    supported: i32,
    value: i32,
}

#[repr(C)]
struct PmLogDataOutput {
    size: i32,
    sensors: [SingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

type Context = *mut c_void;
/// What `GetProcAddress` hands back, before it's cast to the real signature.
type Proc = unsafe extern "system" fn() -> isize;
type MallocCallback = unsafe extern "system" fn(i32) -> *mut c_void;
type CreateFn = unsafe extern "C" fn(MallocCallback, i32, *mut Context) -> i32;
type DestroyFn = unsafe extern "C" fn(Context) -> i32;
type CountFn = unsafe extern "C" fn(Context, *mut i32) -> i32;
type InfoFn = unsafe extern "C" fn(Context, *mut AdapterInfo, i32) -> i32;
type PmLogFn = unsafe extern "C" fn(Context, i32, *mut PmLogDataOutput) -> i32;

/// ADL asks for a memory allocator, but none of the calls used here make it allocate. Should a
/// driver do so anyway, the memory is leaked rather than freed with the wrong allocator.
unsafe extern "system" fn adl_malloc(size: i32) -> *mut c_void {
    let layout = std::alloc::Layout::from_size_align(size.max(1) as usize, 16).expect("valid layout");
    unsafe { std::alloc::alloc_zeroed(layout).cast() }
}

pub struct AdlReader {
    lib: HMODULE,
    ctx: Context,
    destroy: DestroyFn,
    count: CountFn,
    info: InfoFn,
    pmlog: PmLogFn,
}

// SAFETY: ADL2 functions take an explicit context and are used from one thread at a time.
unsafe impl Send for AdlReader {}

impl AdlReader {
    /// `None` on machines without a Radeon driver.
    pub fn new() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryW(w!("atiadlxx.dll")).ok()?;
            let get = |name| GetProcAddress(lib, name);
            let (Some(create), Some(destroy), Some(count), Some(info), Some(pmlog)) = (
                get(s!("ADL2_Main_Control_Create")),
                get(s!("ADL2_Main_Control_Destroy")),
                get(s!("ADL2_Adapter_NumberOfAdapters_Get")),
                get(s!("ADL2_Adapter_AdapterInfo_Get")),
                // Overdrive 8 sensor log: Radeon RX 5000 and newer (and recent APUs).
                get(s!("ADL2_New_QueryPMLogData_Get")),
            ) else {
                let _ = FreeLibrary(lib);
                return None;
            };
            let create: CreateFn = std::mem::transmute(create);
            let mut ctx: Context = std::ptr::null_mut();
            // 0: list every adapter, including GPUs with no display attached (laptop dGPUs).
            if create(adl_malloc, 0, &mut ctx) != ADL_OK || ctx.is_null() {
                let _ = FreeLibrary(lib);
                eprintln!("procwatch: AMD extras unavailable (ADL didn't start)");
                return None;
            }
            Some(Self {
                lib,
                ctx,
                // Plain function pointers from GetProcAddress, cast to the signatures ADL documents.
                destroy: std::mem::transmute::<Proc, DestroyFn>(destroy),
                count: std::mem::transmute::<Proc, CountFn>(count),
                info: std::mem::transmute::<Proc, InfoFn>(info),
                pmlog: std::mem::transmute::<Proc, PmLogFn>(pmlog),
            })
        }
    }

    /// One adapter index per physical AMD GPU (ADL lists one entry per display output).
    fn gpus(&self) -> Vec<i32> {
        unsafe {
            let mut n = 0;
            if (self.count)(self.ctx, &mut n) != ADL_OK || n <= 0 || n > 256 {
                return Vec::new();
            }
            let mut list: Vec<AdapterInfo> = (0..n).map(|_| std::mem::zeroed()).collect();
            let bytes = (n as usize * std::mem::size_of::<AdapterInfo>()) as i32;
            if (self.info)(self.ctx, list.as_mut_ptr(), bytes) != ADL_OK {
                return Vec::new();
            }
            let mut seen = Vec::new();
            let mut out = Vec::new();
            for a in &list {
                if a.vendor_id == AMD_VENDOR && !seen.contains(&(a.bus, a.device, a.function)) {
                    seen.push((a.bus, a.device, a.function));
                    out.push(a.adapter_index);
                }
            }
            out
        }
    }

    /// Fills power, temperature and clock for AMD GPUs. Like NVML, ADL's order can't be matched to
    /// Windows' with several AMD GPUs (e.g. a Ryzen APU plus a Radeon card), so it fills only when
    /// there's exactly one on each side.
    pub fn fill(&self, gpus: &mut [Gpu]) {
        let mut amd: Vec<&mut Gpu> = gpus.iter_mut().filter(|g| is_amd(&g.name)).collect();
        let adapters = self.gpus();
        if amd.len() != 1 || adapters.len() != 1 {
            return;
        }
        let g = &mut amd[0];
        let mut out: PmLogDataOutput = unsafe { std::mem::zeroed() };
        out.size = std::mem::size_of::<PmLogDataOutput>() as i32;
        if unsafe { (self.pmlog)(self.ctx, adapters[0], &mut out) } != ADL_OK {
            return;
        }
        let read = |i: usize| (out.sensors[i].supported != 0).then_some(out.sensors[i].value);
        // Board power (whole card) where the driver reports it, else the chip's own.
        g.power_w = read(PMLOG_BOARD_POWER).or(read(PMLOG_ASIC_POWER)).map(|w| w as f32);
        g.core_mhz = read(PMLOG_CLK_GFXCLK).and_then(|m| u32::try_from(m).ok());
        if g.temp_c.is_none() {
            g.temp_c = read(PMLOG_TEMPERATURE_EDGE).map(|t| t as f32);
        }
    }
}

fn is_amd(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("radeon") || n.starts_with("amd ")
}

impl Drop for AdlReader {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.ctx);
            let _ = FreeLibrary(self.lib);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A wrong struct size means every field after the mistake is read from the wrong place.
    #[test]
    fn layouts_match_the_adl_headers() {
        assert_eq!(std::mem::size_of::<AdapterInfo>(), 4 * 2 + 256 + 4 * 4 + 256 * 2 + 4 * 2 + 256 * 3 + 4);
        assert_eq!(std::mem::size_of::<PmLogDataOutput>(), 4 + 8 * 256);
    }

    // Machines without a Radeon driver: catches a panic instead of simply returning None.
    #[test]
    fn no_radeon_driver_is_none_not_a_crash() {
        if std::path::Path::new(r"C:\Windows\System32\atiadlxx.dll").exists() {
            return;
        }
        assert!(AdlReader::new().is_none());
    }
}
