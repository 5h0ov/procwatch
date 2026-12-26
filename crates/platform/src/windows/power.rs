//! CPU power from the RAPL energy meter that Windows exposes as performance counters
//! (`\Energy Meter(RAPL_Package0_PKG)\Power`, in milliwatts). Readable without admin.
use procwatch_core::model::PowerSample;
use procwatch_core::source::PowerSource;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW,
    PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
};

/// How long to wait before trying again when the counters aren't there (desktop AMD, VMs, ARM).
const RETRY: Duration = Duration::from_secs(60);

struct Counters {
    query: PDH_HQUERY,
    pkg: PDH_HCOUNTER,
    pp0: Option<PDH_HCOUNTER>,
    pp1: Option<PDH_HCOUNTER>,
}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

// SAFETY: PDH handles are plain identifiers; the query is only used from one thread at a time.
unsafe impl Send for Counters {}

struct RaplPower {
    counters: Option<Counters>,
    last_attempt: Option<Instant>,
}

pub fn power_source() -> Box<dyn PowerSource> {
    Box::new(RaplPower { counters: None, last_attempt: None })
}

fn open() -> Option<Counters> {
    unsafe {
        let mut query = PDH_HQUERY::default();
        if PdhOpenQueryW(None, 0, &mut query) != 0 {
            return None;
        }
        let add = |path| {
            let mut c = PDH_HCOUNTER::default();
            (PdhAddEnglishCounterW(query, path, 0, &mut c) == 0).then_some(c)
        };
        let Some(pkg) = add(w!(r"\Energy Meter(RAPL_Package0_PKG)\Power")) else {
            PdhCloseQuery(query);
            return None;
        };
        let pp0 = add(w!(r"\Energy Meter(RAPL_Package0_PP0)\Power"));
        let pp1 = add(w!(r"\Energy Meter(RAPL_Package0_PP1)\Power"));
        PdhCollectQueryData(query);
        Some(Counters { query, pkg, pp0, pp1 })
    }
}

fn read_watts(c: PDH_HCOUNTER) -> Option<f32> {
    let mut v = PDH_FMT_COUNTERVALUE::default();
    let ok = unsafe { PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut v) } == 0;
    // CStatus 0 = valid data. Value is milliwatts.
    (ok && v.CStatus == 0).then_some(unsafe { v.Anonymous.doubleValue } as f32 / 1000.0)
}

impl PowerSource for RaplPower {
    fn sample(&mut self) -> PowerSample {
        if self.counters.is_none() {
            let due = self.last_attempt.is_none_or(|t| t.elapsed() >= RETRY);
            if !due {
                return PowerSample::default();
            }
            self.last_attempt = Some(Instant::now());
            self.counters = open();
        }
        let Some(c) = &self.counters else { return PowerSample::default() };
        if unsafe { PdhCollectQueryData(c.query) } != 0 {
            return PowerSample::default();
        }
        PowerSample {
            package_w: read_watts(c.pkg),
            cores_w: c.pp0.and_then(read_watts),
            igpu_w: c.pp1.and_then(read_watts),
            idle_w: None,
        }
    }
}
