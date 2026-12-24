//! Sorting that doesn't make rows jump: ties keep their previous order, missing values go last,
//! and a frozen sort (pointer over the list) keeps the previous order entirely.
use crate::model::Pid;
use crate::tree::TreeNode;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    Name,
    Pid,
    Memory,
    Cpu,
    Power,
    Disk,
    // Added later; keep new variants at the end so saved settings keep loading.
    Commit,
    Threads,
    Handles,
    CpuTime,
    WorkingSet,
    PeakWorkingSet,
    PagedPool,
    NonPagedPool,
    PageFaults,
    DiskRead,
    DiskWrite,
    IoReads,
    IoWrites,
    BasePriority,
    Session,
    StartTime,
    Status,
    User,
    Description,
    Architecture,
    Elevated,
    CommandLine,
    ImagePath,
    Gpu,
    GpuMemory,
    GpuEngine,
    Network,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortDir {
    Asc,
    Desc,
}

#[derive(Default)]
pub struct StableSorter {
    /// Position of each pid among its siblings in the last result.
    previous: HashMap<Pid, usize>,
}

impl StableSorter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sorts siblings at every level. Parents are compared by their subtree totals.
    pub fn sort(&mut self, nodes: &mut [TreeNode], key: SortKey, dir: SortDir, frozen: bool) {
        self.sort_visible(nodes, key, dir, frozen, None);
    }

    /// Like `sort`, but the hold applies only to rows on screen: the top level and the children
    /// of rows in `open`. Rows inside a closed row are sorted normally, so opening it shows them
    /// in the current order, not the one from when the hold began.
    pub fn sort_visible(
        &mut self,
        nodes: &mut [TreeNode],
        key: SortKey,
        dir: SortDir,
        frozen: bool,
        open: Option<&std::collections::HashSet<Pid>>,
    ) {
        let mut next = HashMap::with_capacity(self.previous.len());
        self.sort_level(nodes, key, dir, frozen, open, &mut next);
        self.previous = next;
    }

    fn sort_level(
        &self,
        nodes: &mut [TreeNode],
        key: SortKey,
        dir: SortDir,
        frozen: bool,
        open: Option<&std::collections::HashSet<Pid>>,
        next: &mut HashMap<Pid, usize>,
    ) {
        let prev = |n: &TreeNode| self.previous.get(&n.row.pid).copied().unwrap_or(usize::MAX);
        if frozen {
            // Known rows keep their old order; new rows follow, sorted normally.
            nodes.sort_by(|a, b| match (prev(a), prev(b)) {
                (usize::MAX, usize::MAX) => compare(a, b, key, dir),
                (x, y) => x.cmp(&y),
            });
        } else {
            nodes.sort_by(|a, b| compare(a, b, key, dir).then_with(|| prev(a).cmp(&prev(b))));
        }
        for (i, n) in nodes.iter_mut().enumerate() {
            next.insert(n.row.pid, i);
            let shown = open.is_none_or(|o| o.contains(&n.row.pid));
            self.sort_level(&mut n.children, key, dir, frozen && shown, open, next);
        }
    }
}

fn compare(a: &TreeNode, b: &TreeNode, key: SortKey, dir: SortDir) -> Ordering {
    let flip = |o: Ordering| if dir == SortDir::Desc { o.reverse() } else { o };
    match key {
        SortKey::Name => flip(a.row.name.to_lowercase().cmp(&b.row.name.to_lowercase())),
        SortKey::Pid => flip(a.row.pid.cmp(&b.row.pid)),
        SortKey::Memory => opt(a.totals.private_bytes, b.totals.private_bytes, flip),
        SortKey::Cpu => opt(a.totals.cpu_percent, b.totals.cpu_percent, flip),
        SortKey::Power => opt(a.totals.power_watts, b.totals.power_watts, flip),
        SortKey::Disk => opt(a.totals.disk_bps, b.totals.disk_bps, flip),
        SortKey::Commit => opt(a.row.commit_bytes, b.row.commit_bytes, flip),
        SortKey::Threads => opt(a.row.threads, b.row.threads, flip),
        SortKey::Handles => opt(a.row.handles, b.row.handles, flip),
        SortKey::CpuTime => opt(a.row.cpu_time_100ns, b.row.cpu_time_100ns, flip),
        SortKey::WorkingSet => opt(a.row.working_set, b.row.working_set, flip),
        SortKey::PeakWorkingSet => opt(a.row.peak_working_set, b.row.peak_working_set, flip),
        SortKey::PagedPool => opt(a.row.paged_pool, b.row.paged_pool, flip),
        SortKey::NonPagedPool => opt(a.row.nonpaged_pool, b.row.nonpaged_pool, flip),
        SortKey::PageFaults => opt(a.row.page_faults, b.row.page_faults, flip),
        SortKey::DiskRead => opt(a.row.disk_read_bps, b.row.disk_read_bps, flip),
        SortKey::DiskWrite => opt(a.row.disk_write_bps, b.row.disk_write_bps, flip),
        SortKey::IoReads => opt(a.row.read_ops, b.row.read_ops, flip),
        SortKey::IoWrites => opt(a.row.write_ops, b.row.write_ops, flip),
        SortKey::BasePriority => opt(a.row.base_priority, b.row.base_priority, flip),
        SortKey::Session => opt(a.row.session_id, b.row.session_id, flip),
        SortKey::StartTime => opt(a.row.start_time, b.row.start_time, flip),
        SortKey::Status => flip((a.row.status as u8).cmp(&(b.row.status as u8))),
        SortKey::User => text(a.row.details.user.as_deref(), b.row.details.user.as_deref(), flip),
        SortKey::Description => text(a.row.details.description.as_deref(), b.row.details.description.as_deref(), flip),
        SortKey::Architecture => text(a.row.details.arch, b.row.details.arch, flip),
        SortKey::Elevated => opt(a.row.details.elevated, b.row.details.elevated, flip),
        SortKey::CommandLine => text(a.row.cmdline.as_deref(), b.row.cmdline.as_deref(), flip),
        SortKey::ImagePath => text(
            a.row.exe_path.as_deref().and_then(|p| p.to_str()),
            b.row.exe_path.as_deref().and_then(|p| p.to_str()),
            flip,
        ),
        SortKey::Gpu => opt(a.totals.gpu_percent, b.totals.gpu_percent, flip),
        SortKey::GpuMemory => opt(a.totals.gpu_dedicated, b.totals.gpu_dedicated, flip),
        SortKey::GpuEngine => text(a.row.gpu_engine.as_deref(), b.row.gpu_engine.as_deref(), flip),
        SortKey::Network => opt(a.totals.net_bps, b.totals.net_bps, flip),
    }
}

fn text(a: Option<&str>, b: Option<&str>, flip: impl Fn(Ordering) -> Ordering) -> Ordering {
    opt(a.map(str::to_lowercase), b.map(str::to_lowercase), flip)
}

/// `None` always sorts last, whichever way the column is sorted.
fn opt<T: PartialOrd>(a: Option<T>, b: Option<T>, flip: impl Fn(Ordering) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) => flip(a.partial_cmp(&b).unwrap_or(Ordering::Equal)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}
