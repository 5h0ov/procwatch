//! Small wrapper over Windows performance counters (PDH), used by the GPU, thermal, disk and
//! CPU-frequency readers. Counters that don't exist on a machine are simply skipped.
use windows::core::PCWSTR;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_MORE_DATA,
};

/// Values above 100 (e.g. % counters summed across processes) are not clipped. Missing from the `windows` crate.
const PDH_FMT_NOCAP100: PDH_FMT = PDH_FMT(0x0000_8000);

pub struct Query {
    query: PDH_HQUERY,
    counters: Vec<Option<PDH_HCOUNTER>>,
}

// SAFETY: PDH handles are plain identifiers and each Query is used from one thread at a time.
unsafe impl Send for Query {}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl Query {
    /// Opens a query with these counter paths (wildcards allowed). Paths that don't exist on this
    /// machine are kept as `None` so `read(i)` indices stay stable.
    pub fn open(paths: &[&str]) -> Option<Query> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }
        let counters = paths
            .iter()
            .map(|p| {
                let w = wide(p);
                let mut c = PDH_HCOUNTER::default();
                (unsafe { PdhAddEnglishCounterW(query, PCWSTR(w.as_ptr()), 0, &mut c) } == 0).then_some(c)
            })
            .collect();
        let q = Query { query, counters };
        q.collect();
        Some(q)
    }

    /// Takes a new reading of every counter. Rate counters need two readings before values appear.
    pub fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.query) == 0 }
    }

    /// `(instance name, value)` for counter `i`, valid values only.
    pub fn read(&self, i: usize) -> Vec<(String, f64)> {
        let Some(Some(c)) = self.counters.get(i) else { return Vec::new() };
        let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | PDH_FMT_NOCAP100.0);
        let (mut bytes, mut count) = (0u32, 0u32);
        let rc = unsafe { PdhGetFormattedCounterArrayW(*c, fmt, &mut bytes, &mut count, None) };
        if rc != PDH_MORE_DATA || bytes == 0 {
            return Vec::new();
        }
        // u64 buffer for alignment; the item array is followed by the name strings it points into.
        let mut buf = vec![0u64; bytes as usize / 8 + 1];
        let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
        if unsafe { PdhGetFormattedCounterArrayW(*c, fmt, &mut bytes, &mut count, Some(items)) } != 0 {
            return Vec::new();
        }
        let items = unsafe { std::slice::from_raw_parts(items, count as usize) };
        items
            .iter()
            // NEW_DATA (1) is also a usable reading; it marks instances that appeared since the last collect.
            .filter(|it| it.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA || it.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA)
            .map(|it| {
                let name = unsafe { it.szName.to_string() }.unwrap_or_default();
                (name, unsafe { it.FmtValue.Anonymous.doubleValue })
            })
            .collect()
    }
}
