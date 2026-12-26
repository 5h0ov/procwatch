//! Battery charge, charge/discharge rate in watts, capacities and time left. `None` on machines
//! without one. Reads the battery driver directly (as HWiNFO and `powercfg /batteryreport` do):
//! it's the only place Windows gives the design capacity, and its rate is the live reading rather
//! than the smoothed one in SYSTEM_BATTERY_STATE.
use procwatch_core::hardware::Battery;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Power::*;
use windows::Win32::System::IO::DeviceIoControl;

/// Windows uses this for "unknown" in EstimatedTime and Rate.
const UNKNOWN: u32 = 0xFFFF_FFFF;

/// While the window is hidden, how often the battery driver is asked for its capacities.
const DRIVER_EVERY_HIDDEN: Duration = Duration::from_secs(60);

/// Keeps the driver's last answer, so it needn't be asked every tick while nobody is looking.
#[derive(Default)]
pub struct BatteryReader {
    driver: Option<(Driver, Instant)>,
}

impl BatteryReader {
    /// `live`: ask the driver this tick. Its answer costs ~15 ms (the embedded controller is slow),
    /// so while the window is hidden the capacities come from the last answer (at most a minute
    /// old) and the rate from Windows' smoothed one; showing the window goes back to live readings.
    pub fn sample(&mut self, live: bool) -> Option<Battery> {
        let mut s = SYSTEM_BATTERY_STATE::default();
        let size = std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32;
        unsafe { CallNtPowerInformation(SystemBatteryState, None, 0, Some(&mut s as *mut _ as *mut _), size) }
            .ok()
            .ok()?;
        if !s.BatteryPresent || s.MaxCapacity == 0 {
            return None;
        }
        // Rate is milliwatts, signed (negative while discharging), stored in an unsigned field.
        let mut rate = (s.Rate != UNKNOWN && s.Rate != 0).then_some(s.Rate as i32 as f32 / 1000.0);
        let mut full = s.MaxCapacity;
        let mut design = None;
        let mut ups = false;
        if live || self.driver.as_ref().is_none_or(|(_, at)| at.elapsed() >= DRIVER_EVERY_HIDDEN) {
            self.driver = driver().map(|d| (d, Instant::now()));
        }
        if let Some((d, _)) = &self.driver {
            if live {
                rate = d.rate_mw.map(|r| r as f32 / 1000.0).or(rate);
            }
            full = d.full_mwh.unwrap_or(full);
            design = d.design_mwh;
            ups = d.short_term;
        }
        Some(Battery { ups, ..battery(&s, rate, full, design) })
    }
}

fn battery(s: &SYSTEM_BATTERY_STATE, rate: Option<f32>, full: u32, design: Option<u32>) -> Battery {
    let remaining = s.RemainingCapacity as f32 / 1000.0;
    // Windows' own estimate needs a minute or so after unplugging; until then work it out from the
    // charge left and the live rate (the same sum Windows makes).
    let minutes_left = match (s.Discharging, s.EstimatedTime != UNKNOWN, rate) {
        (true, true, _) => Some(s.EstimatedTime / 60),
        (true, false, Some(r)) if r < -0.5 => Some((remaining / -r * 60.0) as u32),
        _ => None,
    };
    Battery {
        percent: Some((s.RemainingCapacity as f32 / s.MaxCapacity as f32 * 100.0).min(100.0)),
        charging: Some(s.Charging),
        rate_w: rate,
        // Capacities are milliwatt-hours.
        full_wh: Some(full as f32 / 1000.0),
        design_wh: design.filter(|&d| d > 0).map(|d| d as f32 / 1000.0),
        minutes_left,
        ups: false,
    }
}

struct Driver {
    rate_mw: Option<i32>,
    /// None when the battery reports capacities in relative units, not mWh.
    full_mwh: Option<u32>,
    design_mwh: Option<u32>,
    /// A UPS rather than a battery in the PC.
    short_term: bool,
}

/// The first battery's device path, found once (listing devices is the slow part).
fn path() -> Option<&'static [u16]> {
    static PATH: OnceLock<Option<Vec<u16>>> = OnceLock::new();
    PATH.get_or_init(|| unsafe {
        let mut len = 0u32;
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        if CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVICE_BATTERY, PCWSTR::null(), flags) != CR_SUCCESS
            || len <= 1
        {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&GUID_DEVICE_BATTERY, PCWSTR::null(), &mut buf, flags) != CR_SUCCESS {
            return None;
        }
        // A list of NUL-terminated paths; keep the first, with its NUL.
        let end = buf.iter().position(|&c| c == 0)?;
        (end > 0).then(|| buf[..=end].to_vec())
    })
    .as_deref()
}

fn driver() -> Option<Driver> {
    let path = path()?;
    let h = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            0x8000_0000 | 0x4000_0000, // GENERIC_READ | GENERIC_WRITE, which the battery IOCTLs require
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    let d = query(h);
    unsafe {
        let _ = CloseHandle(h);
    }
    d
}

fn query(h: HANDLE) -> Option<Driver> {
    let mut tag = 0u32;
    ioctl(h, IOCTL_BATTERY_QUERY_TAG, &0u32, &mut tag)?;
    if tag == 0 {
        return None;
    }
    let mut info = BATTERY_INFORMATION::default();
    let q = BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: BatteryInformation, AtRate: 0 };
    ioctl(h, IOCTL_BATTERY_QUERY_INFORMATION, &q, &mut info)?;
    // BATTERY_IS_SHORT_TERM: the battery only bridges a power cut, which is what a UPS reports
    // (Windows lists a USB-connected UPS as a battery).
    let short_term = info.Capabilities & 0x2000_0000 != 0;
    // Capacities reported in relative units instead of mWh can't be shown as Wh (UPSes often do).
    if info.Capabilities & BATTERY_CAPACITY_RELATIVE != 0 {
        return Some(Driver { rate_mw: None, full_mwh: None, design_mwh: None, short_term });
    }
    let wait = BATTERY_WAIT_STATUS { BatteryTag: tag, ..Default::default() };
    let mut st = BATTERY_STATUS::default();
    let rate = ioctl(h, IOCTL_BATTERY_QUERY_STATUS, &wait, &mut st)
        .and_then(|_| (st.Rate as u32 != BATTERY_UNKNOWN_RATE && st.Rate != 0).then_some(st.Rate));
    Some(Driver {
        rate_mw: rate,
        full_mwh: Some(info.FullChargedCapacity),
        design_mwh: Some(info.DesignedCapacity),
        short_term,
    })
}

fn ioctl<I, O>(h: HANDLE, code: u32, input: &I, out: &mut O) -> Option<()> {
    let mut got = 0u32;
    unsafe {
        DeviceIoControl(
            h,
            code,
            Some(input as *const I as *const _),
            std::mem::size_of::<I>() as u32,
            Some(out as *mut O as *mut _),
            std::mem::size_of::<O>() as u32,
            Some(&mut got),
            None,
        )
    }
    .ok()
}
