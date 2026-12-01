//! Fixed-size history for the small charts.
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct History<T> {
    values: VecDeque<T>,
    capacity: usize,
}

impl<T: Copy> History<T> {
    pub fn new(capacity: usize) -> Self {
        Self { values: VecDeque::with_capacity(capacity), capacity }
    }

    pub fn push(&mut self, v: T) {
        if self.values.len() == self.capacity {
            self.values.pop_front();
        }
        self.values.push_back(v);
    }

    /// Oldest first.
    pub fn iter(&self) -> impl Iterator<Item = T> + '_ {
        self.values.iter().copied()
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn last(&self) -> Option<T> {
        self.values.back().copied()
    }
}

/// Five minutes at the default 1 s refresh.
pub const SYSTEM_HISTORY_LEN: usize = 300;

#[derive(Clone, Debug)]
pub struct SystemHistory {
    pub cpu: History<f32>,
    pub mem_used: History<u64>,
    pub package_w: History<Option<f32>>,
    /// Per-device and per-core series for the hardware pages.
    pub devices: SeriesStore,
}

impl Default for SystemHistory {
    fn default() -> Self {
        Self {
            cpu: History::new(SYSTEM_HISTORY_LEN),
            mem_used: History::new(SYSTEM_HISTORY_LEN),
            package_w: History::new(SYSTEM_HISTORY_LEN),
            devices: SeriesStore::new(SYSTEM_HISTORY_LEN),
        }
    }
}

/// How long a series is kept after its device stops reporting.
const KEEP_UNSEEN: std::time::Duration = std::time::Duration::from_secs(60);

/// Named histories for per-device charts ("gpu:<id>/busy", "disk:<id>/read", "core:3/mhz"...).
/// A series missing from an update gets a gap; one unseen for 60 s is dropped.
#[derive(Clone, Debug)]
pub struct SeriesStore {
    capacity: usize,
    series: std::collections::HashMap<String, (History<Option<f32>>, std::time::Instant)>,
}

impl SeriesStore {
    pub fn new(capacity: usize) -> Self {
        Self { capacity, series: Default::default() }
    }

    pub fn push_all(&mut self, values: impl IntoIterator<Item = (String, Option<f32>)>, now: std::time::Instant) {
        let mut seen = std::collections::HashSet::new();
        for (name, v) in values {
            let cap = self.capacity;
            let e = self.series.entry(name.clone()).or_insert_with(|| (History::new(cap), now));
            e.0.push(v);
            e.1 = now;
            seen.insert(name);
        }
        self.series.retain(|name, (h, last)| {
            if seen.contains(name) {
                return true;
            }
            h.push(None);
            now.saturating_duration_since(*last) < KEEP_UNSEEN
        });
    }

    pub fn get(&self, name: &str) -> Option<&History<Option<f32>>> {
        self.series.get(name).map(|s| &s.0)
    }
}
