//! The process list's columns: titles, sort keys, widths (planned, fitted and remembered), the
//! whole-system figure above each title, and the right-click column picker.
use crate::format;
use egui::Ui;
use procwatch_core::model::Snapshot;
use procwatch_core::settings::Column;
use procwatch_core::sort::{SortDir, SortKey};

/// Each column's preferred width (its share of the table), set by dragging a divider. Kept with
/// the other tables' widths (columns.rs), so it survives a restart and "Reset layout" clears it.
fn saved_share(c: Column) -> Option<f32> {
    crate::widgets::columns::saved_width("process", Column::ALL.iter().position(|&x| x == c)?)
}

fn save_share(c: Column, w: f32) {
    if let Some(i) = Column::ALL.iter().position(|&x| x == c) {
        crate::widgets::columns::remember_width("process", i, w);
    }
}

/// A column's starting share of the width and the narrowest it gets before the table scrolls.
pub(super) fn base_width(c: Column) -> (f32, f32) {
    match c {
        Column::Name => (260.0, 160.0),
        Column::CommandLine | Column::ImagePath => (320.0, 120.0),
        Column::Description => (220.0, 100.0),
        Column::GpuEngine => (110.0, 80.0),
        // "GPU 1  38.7%": the GPU's number sits beside the value.
        Column::Gpu => (112.0, 96.0),
        Column::User => (110.0, 70.0),
        // Room for "1,179.2 MB" or "12.3 MB/s" and the header's total above it, no more.
        _ => (84.0, 60.0),
    }
}

/// This frame's widths for `cols` in `room`, and the preferences they came from (needed to turn a
/// dragged divider back into a preference, see `keep_dragged`).
pub(super) fn plan(cols: &[Column], room: f32) -> (Vec<f32>, Vec<f32>) {
    let pref: Vec<f32> = cols.iter().map(|c| saved_share(*c).unwrap_or(base_width(*c).0)).collect();
    let mins: Vec<f32> = cols.iter().map(|c| base_width(*c).1).collect();
    let grow: Vec<bool> = cols.iter().map(|c| !numeric(*c)).collect();
    (fit(&pref, &mins, &grow, room), pref)
}

/// A divider the user dragged: that column's width differs from the plan. Keep it as the
/// column's new share, so later window resizes keep the user's proportions.
pub(super) fn keep_dragged(cols: &[Column], planned: &[f32], pref: &[f32], actual: &[f32]) {
    if actual.len() == cols.len() && planned.len() == cols.len() {
        for (i, c) in cols.iter().enumerate() {
            if (actual[i] - planned[i]).abs() > 1.5 && planned[i] > 0.0 {
                save_share(*c, pref[i] * actual[i] / planned[i]);
            }
        }
    }
}

/// Shares `room` between columns. With room to spare, every column gets its preferred width and
/// only the `grow` ones (text: Name, Command line) take the rest, as in Task Manager: a number
/// column stretched across half the window is harder to read, not easier. With too little room,
/// columns shrink in proportion, never below `min`; when even the minimums don't fit, every
/// column gets its minimum and the table scrolls sideways.
fn fit(pref: &[f32], min: &[f32], grow: &[bool], room: f32) -> Vec<f32> {
    let total: f32 = pref.iter().sum();
    let growing: f32 = pref.iter().zip(grow).filter(|(_, g)| **g).map(|(p, _)| p).sum();
    if room >= total && growing > 0.0 {
        let extra = room - total;
        return pref.iter().zip(grow).map(|(p, g)| if *g { p + extra * p / growing } else { *p }).collect();
    }
    let mut fixed = vec![false; pref.len()];
    let mut out = pref.to_vec();
    // A column pushed below its minimum is pinned there; the rest share what's left. Each pass
    // pins at least one more column or finishes, so this ends within `n` passes.
    for _ in 0..pref.len() {
        let pinned: f32 = (0..pref.len()).filter(|&i| fixed[i]).map(|i| min[i]).sum();
        let free: f32 = (0..pref.len()).filter(|&i| !fixed[i]).map(|i| pref[i]).sum();
        let scale = if free > 0.0 { ((room - pinned) / free).max(0.0) } else { 0.0 };
        let mut changed = false;
        for i in 0..pref.len() {
            if fixed[i] {
                out[i] = min[i];
            } else {
                out[i] = pref[i] * scale;
                if out[i] < min[i] {
                    fixed[i] = true;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    out.iter().zip(min).map(|(w, m)| w.max(*m)).collect()
}

pub(super) fn header(c: Column) -> &'static str {
    match c {
        Column::Name => "Name",
        Column::Pid => "PID",
        Column::Memory => "Memory",
        Column::Cpu => "CPU",
        Column::Power => "Power (Est.)",
        Column::Disk => "Disk",
        Column::Commit => "Commit",
        Column::Threads => "Threads",
        Column::Handles => "Handles",
        Column::CommandLine => "Command line",
        Column::Status => "Status",
        Column::User => "User",
        Column::Description => "Description",
        Column::CpuTime => "CPU time",
        Column::WorkingSet => "Working set",
        Column::PeakWorkingSet => "Peak working set",
        Column::PagedPool => "Paged pool",
        Column::NonPagedPool => "Non-paged pool",
        Column::PageFaults => "Page faults",
        Column::DiskRead => "Disk read",
        Column::DiskWrite => "Disk write",
        Column::IoReads => "I/O reads",
        Column::IoWrites => "I/O writes",
        Column::BasePriority => "Priority",
        Column::Session => "Session",
        Column::Architecture => "Architecture",
        Column::Elevated => "Elevated",
        Column::StartTime => "Started",
        Column::ImagePath => "Image path",
        Column::Gpu => "GPU",
        Column::GpuMemory => "GPU memory",
        Column::GpuEngine => "GPU engine",
        Column::Network => "Network",
    }
}

pub(super) fn sort_key(c: Column) -> SortKey {
    match c {
        Column::Name => SortKey::Name,
        Column::Pid => SortKey::Pid,
        Column::Memory => SortKey::Memory,
        Column::Cpu => SortKey::Cpu,
        Column::Power => SortKey::Power,
        Column::Disk => SortKey::Disk,
        Column::Commit => SortKey::Commit,
        Column::Threads => SortKey::Threads,
        Column::Handles => SortKey::Handles,
        Column::CommandLine => SortKey::CommandLine,
        Column::Status => SortKey::Status,
        Column::User => SortKey::User,
        Column::Description => SortKey::Description,
        Column::CpuTime => SortKey::CpuTime,
        Column::WorkingSet => SortKey::WorkingSet,
        Column::PeakWorkingSet => SortKey::PeakWorkingSet,
        Column::PagedPool => SortKey::PagedPool,
        Column::NonPagedPool => SortKey::NonPagedPool,
        Column::PageFaults => SortKey::PageFaults,
        Column::DiskRead => SortKey::DiskRead,
        Column::DiskWrite => SortKey::DiskWrite,
        Column::IoReads => SortKey::IoReads,
        Column::IoWrites => SortKey::IoWrites,
        Column::BasePriority => SortKey::BasePriority,
        Column::Session => SortKey::Session,
        Column::Architecture => SortKey::Architecture,
        Column::Elevated => SortKey::Elevated,
        Column::StartTime => SortKey::StartTime,
        Column::ImagePath => SortKey::ImagePath,
        Column::Gpu => SortKey::Gpu,
        Column::GpuMemory => SortKey::GpuMemory,
        Column::GpuEngine => SortKey::GpuEngine,
        Column::Network => SortKey::Network,
    }
}

/// The sort after a click on `k`'s header: the same column flips, a new one starts in its natural
/// direction (names and PIDs A→Z, numbers biggest first).
pub(super) fn next_sort(current: (SortKey, SortDir), k: SortKey) -> (SortKey, SortDir) {
    if current.0 == k {
        (k, if current.1 == SortDir::Asc { SortDir::Desc } else { SortDir::Asc })
    } else if matches!(k, SortKey::Name | SortKey::Pid) {
        (k, SortDir::Asc)
    } else {
        (k, SortDir::Desc)
    }
}

/// The sort to use with `shown` on screen: the saved one, unless its column isn't there (Network
/// without administrator, or a column the user hid). Then the default, or by name where that column
/// is hidden too. The saved sort isn't changed, so it comes back with its column.
pub(super) fn shown_sort(saved: (SortKey, SortDir), shown: &[Column]) -> (SortKey, SortDir) {
    let on_screen = |s: &(SortKey, SortDir)| shown.iter().any(|c| sort_key(*c) == s.0);
    let default = procwatch_core::settings::Settings::default().sort;
    [saved, default].into_iter().find(on_screen).unwrap_or((SortKey::Name, SortDir::Asc))
}

/// The saved columns after a change to the ones on screen: those this session can't show keep their
/// places, instead of moving to the end.
pub(super) fn with_unavailable(mut changed: Vec<Column>, saved: &[Column]) -> Vec<Column> {
    for (i, c) in saved.iter().enumerate().filter(|(_, c)| !available(**c)) {
        changed.insert(i.min(changed.len()), *c);
    }
    changed
}

/// Right-aligned headers for number columns, so the header sits over its numbers.
pub(super) fn numeric(c: Column) -> bool {
    !matches!(
        c,
        Column::Name
            | Column::Status
            | Column::User
            | Column::Description
            | Column::CommandLine
            | Column::ImagePath
            | Column::GpuEngine
            | Column::Architecture
            | Column::Elevated
            | Column::StartTime
            | Column::BasePriority
    )
}

/// Whether this system can fill column `c` (Network needs `caps().process_network`).
pub(super) fn available(c: Column) -> bool {
    c != Column::Network || procwatch_platform::caps().process_network
}

pub(super) fn column_picker(ui: &mut Ui, out: &mut Option<Vec<Column>>, current: &[Column], p: crate::theme::Palette) {
    ui.set_min_width(200.0);
    crate::widgets::scroll::scroll(ui, "column-picker", 420.0, p, crate::widgets::scroll::Arrows::Scroll, |ui| {
        for c in Column::ALL.into_iter().filter(|c| available(*c)) {
            let mut on = current.contains(&c);
            // The name column is how rows are told apart, so it always stays.
            let enabled = c != Column::Name;
            let name = header(c);
            if crate::widgets::access::add_enabled(ui, enabled, egui::Checkbox::new(&mut on, name), name).changed() {
                let mut cols: Vec<Column> = current.to_vec();
                if on {
                    cols.push(c);
                } else {
                    cols.retain(|x| *x != c);
                }
                *out = Some(cols);
            }
        }
        // Shown but off where only administrators can have it, with the way to get it.
        if !available(Column::Network) && procwatch_platform::caps().can_elevate {
            ui.separator();
            ui.add_enabled(false, egui::Checkbox::new(&mut false, "Network (needs administrator)"));
            // Reopens on Overview, where the process list lives.
            crate::pages::settings::restart_as_admin_button(ui, "overview");
        }
    });
}

/// The whole-system figure shown above a column's name, for columns where one means something.
pub(super) fn column_total(c: Column, snap: &Snapshot) -> Option<String> {
    let sys = &snap.system;
    let sum = |f: fn(&procwatch_core::model::ProcessRow) -> Option<f64>| -> Option<f64> {
        let v: Vec<f64> = snap.processes.iter().filter_map(f).collect();
        (!v.is_empty()).then(|| v.iter().sum())
    };
    match c {
        Column::Cpu => (sys.logical_cpus > 0).then(|| format!("{:.0}%", sys.cpu_busy_percent)),
        Column::Memory => {
            (sys.mem_total > 0).then(|| format!("{:.0}%", sys.mem_used as f64 * 100.0 / sys.mem_total as f64))
        }
        Column::Power => snap.power.package_w.map(|w| format!("{w:.1} W")),
        Column::DiskRead => sum(|r| r.disk_read_bps).map(|b| format::rate(Some(b))),
        Column::DiskWrite => sum(|r| r.disk_write_bps).map(|b| format::rate(Some(b))),
        // Every process's traffic, as the column shows it (not the network cards' counters, which
        // also see traffic no process owns).
        Column::Network => sum(|r| r.net_bps).map(|b| format::bits(Some(b))),
        Column::Gpu => {
            snap.hardware.gpus.iter().filter_map(|g| g.busy_percent).reduce(f32::max).map(|v| format!("{v:.0}%"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sorted by Network as administrator, then restarted without: the column was hidden but still
    // sorted by, so every row tied and the list was in no order, with no arrow on any header.
    #[test]
    fn never_sorted_by_a_column_that_is_not_shown() {
        let network = (SortKey::Network, SortDir::Asc);
        let cpu = (SortKey::Cpu, SortDir::Desc);
        assert_eq!(shown_sort(network, &[Column::Name, Column::Cpu, Column::Network]), network);
        assert_eq!(shown_sort(network, &[Column::Name, Column::Cpu]), cpu);
        assert_eq!(shown_sort(network, &[Column::Name, Column::Memory]), (SortKey::Name, SortDir::Asc));
    }

    // Shrinking the window must stop at the minimums (then the table scrolls) instead of squeezing
    // columns unreadably; growing it must fill the width (no gap at the end) through the text
    // column alone, so number columns don't stretch across the window.
    #[test]
    fn shares_width_and_respects_minimums() {
        let (pref, min, grow) = ([300.0, 100.0, 100.0], [160.0, 64.0, 64.0], [true, false, false]);
        assert_eq!(fit(&pref, &min, &grow, 1000.0), vec![800.0, 100.0, 100.0]);
        assert_eq!(fit(&pref, &min, &grow, 300.0), vec![172.0, 64.0, 64.0]);
        assert_eq!(fit(&pref, &min, &grow, 100.0), vec![160.0, 64.0, 64.0]);
    }
}
