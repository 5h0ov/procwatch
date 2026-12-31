//! The process list's rows, grouped, sorted and searched, rebuilt only when the snapshot or a
//! view option changes rather than every frame.
use super::{ProcessList, SETTLED};
use procwatch_core::model::{Pid, ProcessRow, Snapshot};
use procwatch_core::settings::Settings;
use procwatch_core::sort::{SortDir, SortKey};
use procwatch_core::tree::{build_tree, group_by_app, TreeNode};
use procwatch_core::view::search;
use std::collections::HashSet;
use std::time::Instant;

pub(super) struct Cache {
    key: (Instant, bool, SortKey, SortDir, String, bool),
    pub(super) nodes: Vec<TreeNode>,
    pub(super) max: [f64; 5], // memory, cpu, power, disk, network
    /// While searching: rows that match themselves (the others contain a match).
    pub(super) matched: HashSet<Pid>,
}

impl ProcessList {
    pub(super) fn refresh_cache(&mut self, snap: &Snapshot, s: &Settings, sort: (SortKey, SortDir)) {
        let key = (snap.taken_at, s.group_by_app, sort.0, sort.1, self.search.clone(), self.hovering);
        if self.cache.as_ref().is_some_and(|c| c.key == key) {
            return;
        }
        // "By app" hides System Idle Process (PID 0) like Task Manager's Processes tab: it is idle
        // time, not a program, and would always top the CPU sort. Flat keeps it, like the Details tab.
        let mut nodes = if s.group_by_app {
            group_by_app(&snap.processes).into_iter().filter(|n| n.row.pid != 0).collect()
        } else {
            flat(&snap.processes)
        };
        let settled = self.readings >= SETTLED;
        if self.cache.as_ref().is_none_or(|c| c.key.0 != snap.taken_at) {
            self.readings = self.readings.saturating_add(1).min(SETTLED);
        }
        // Back from the tray, minimised or another page: the list wasn't drawn for a while, and the
        // order from before would stay for as long as the pointer is over it.
        let limit = std::time::Duration::from_millis(s.refresh_ms * 3);
        let away = self.cache.as_ref().is_some_and(|c| snap.taken_at.saturating_duration_since(c.key.0) > limit);
        // Clicking a header while hovering must still re-sort; only data updates are held.
        let sort_changed =
            self.cache.as_ref().is_none_or(|c| (c.key.2, c.key.3, c.key.1) != (sort.0, sort.1, s.group_by_app));
        let held = self.hovering && !sort_changed && settled && !away;
        self.sorter.sort_visible(&mut nodes, sort.0, sort.1, held, Some(&self.expanded));
        let found = search(&nodes, &self.search);
        let (nodes, matched) = (found.nodes, found.matched);
        let mut max = [0f64; 5];
        for n in &nodes {
            max[0] = max[0].max(n.totals.private_bytes.unwrap_or(0) as f64);
            max[1] = max[1].max(n.totals.cpu_percent.unwrap_or(0.0) as f64);
            max[2] = max[2].max(n.totals.power_watts.unwrap_or(0.0) as f64);
            max[3] = max[3].max(n.totals.disk_bps.unwrap_or(0.0));
            max[4] = max[4].max(n.totals.net_bps.unwrap_or(0.0));
        }
        self.cache = Some(Cache { key, nodes, max, matched });
    }
}

fn flat(rows: &[ProcessRow]) -> Vec<TreeNode> {
    let rows: Vec<_> = rows
        .iter()
        .cloned()
        .map(|mut r| {
            r.parent = None;
            r
        })
        .collect();
    build_tree(&rows)
}
