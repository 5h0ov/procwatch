use super::{facts, fill_chart, series, small_charts, HwPane};
use crate::format;
use crate::theme::Palette;
use crate::widgets::chart::fmt;
use egui::{RichText, Ui};
use procwatch_core::hardware::{Gpu, GpuKind, ProcessGpu};
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;

fn find<'a>(id: &str, snap: &'a Snapshot) -> Option<&'a Gpu> {
    snap.hardware.gpus.iter().find(|g| g.id == id)
}

pub fn header(id: &str, snap: &Snapshot) -> (String, String) {
    let Some(g) = find(id, snap) else { return ("GPU".into(), String::new()) };
    let kind = match g.kind {
        GpuKind::Integrated => "Integrated",
        GpuKind::Discrete => "Dedicated",
        GpuKind::Npu => "NPU",
        GpuKind::Other => "Adapter",
    };
    (g.label(), format!("{} · {kind}", g.name))
}

/// "Off (saving power)" for a reading an idle, switched-off GPU can't give, instead of a dash or an
/// old value.
pub fn off_or(g: &Gpu, reading: String) -> String {
    if g.powered_off {
        "Off (saving power)".into()
    } else {
        reading
    }
}

fn mem(used: Option<u64>, total: Option<u64>) -> String {
    match (used, total) {
        (Some(u), Some(t)) => format!("{} / {}", format::gigabytes(u), format::gigabytes(t)),
        (Some(u), None) => format::gigabytes(u),
        _ => format::DASH.into(),
    }
}

pub fn pane(ui: &mut Ui, pane: HwPane, id: &str, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let Some(g) = find(id, snap) else { return };
    match pane {
        HwPane::Facts => {
            let mut rows = vec![
                ("Utilisation", format::percent(g.busy_percent)),
                ("Temperature", off_or(g, format::celsius(g.temp_c))),
                ("Power", off_or(g, format::watts(g.power_w))),
                ("Dedicated memory", mem(g.dedicated_used, g.dedicated_total)),
                ("Shared memory", mem(g.shared_used, g.shared_total)),
                ("Core clock", format::mhz(g.core_mhz)),
                ("Memory clock", format::mhz(g.mem_mhz)),
            ];
            // The card's own fan (desktop cards report it as a share of full speed). On a laptop the
            // card has no fan of its own: the laptop's GPU fan reading is used instead, and with
            // neither the row is left out rather than showing a dash that looked like no access.
            let laptop_fan = (g.kind == procwatch_core::hardware::GpuKind::Discrete)
                .then(|| snap.hardware.sensor(procwatch_core::hardware::FAN_GPU))
                .flatten();
            match (g.fan_percent, laptop_fan) {
                (Some(f), _) => rows.push(("Fan", format!("{f}%"))),
                (None, Some(rpm)) => rows.push(("Fan", format!("{} RPM", format::thousands(rpm.round() as u64)))),
                (None, None) => {}
            }
            rows.push(("Driver", g.driver.clone().unwrap_or_else(|| format::DASH.into())));
            facts(ui, "gpu-facts", &rows, p)
        }
        HwPane::Utilisation => fill_chart(
            ui,
            &format::percent(g.busy_percent),
            series(h, &format!("gpu:{id}/busy")),
            Some(100.0),
            fmt::percent,
            p,
        ),
        HwPane::Engines => {
            let items: Vec<_> = g
                .engines
                .iter()
                .map(|(name, pct)| (name.clone(), format::percent(Some(*pct)), series(h, &format!("gpu:{id}/{name}"))))
                .collect();
            small_charts(ui, &items, 100.0, fmt::percent, p);
        }
        HwPane::GpuMemory => fill_chart(
            ui,
            &mem(g.memory_used(), g.memory_total()),
            series(h, &format!("gpu:{id}/memory")),
            g.memory_total().map(|t| t as f32),
            fmt::gigabytes,
            p,
        ),
        HwPane::GpuTemp => fill_chart(
            ui,
            &off_or(g, format::celsius(g.temp_c)),
            series(h, &format!("gpu:{id}/temp")),
            Some(100.0),
            fmt::celsius,
            p,
        ),
        HwPane::GpuProcesses => {
            let memory = |u: &ProcessGpu| g.kind.memory(Some(u.dedicated), Some(u.shared));
            let mut users: Vec<_> = snap
                .hardware
                .per_process_gpu
                .iter()
                .filter(|x| x.gpu_id == g.id && (x.percent > 0.0 || memory(x) > Some(0)))
                .collect();
            users.sort_by(|a, b| b.percent.total_cmp(&a.percent).then(memory(b).cmp(&memory(a))));
            let name_of = |pid| {
                snap.processes.iter().find(|r| r.pid == pid).map_or_else(|| format!("PID {pid}"), |r| r.name.clone())
            };
            if users.is_empty() {
                ui.label(RichText::new("No process is using this GPU right now.").color(p.muted));
                return;
            }
            use crate::widgets::columns;
            use crate::widgets::columns::Column;
            // One key for every GPU's list: GPU ids can change between boots, and it's the same table.
            const KEY: &str = "hw:gpu-processes";
            // The 15 busiest, busiest first; other sorts reorder those 15 (or, by memory, pick the
            // 15 biggest).
            let show_memory = ui.available_width() >= 232.0;
            let default = columns::SortState { col: 1, asc: false };
            let sort = columns::sort(KEY, default);
            let sort = sort.while_shown(show_memory || sort.col != 2, default);
            if sort.col == 2 {
                users.sort_by(|a, b| columns::by(memory(a), memory(b), sort.asc));
            }
            users.truncate(15);
            let mut rows: Vec<_> = users.into_iter().map(|u| (name_of(u.pid), u)).collect();
            rows.sort_by(|(na, a), (nb, b)| match sort.col {
                0 => columns::by(columns::text_key(na), columns::text_key(nb), sort.asc),
                1 => columns::by(Some(a.percent), Some(b.percent), sort.asc),
                _ => columns::by(memory(a), memory(b), sort.asc),
            });
            let cols = [
                columns::Col::text("Process", Column::remainder().at_least(70.0).clip(true)),
                columns::Col::num("GPU", Column::initial(56.0).at_least(52.0)),
                // Left out of a card too narrow for it, rather than cut off.
                columns::Col::num("Memory", Column::initial(76.0).at_least(70.0)).shown(show_memory),
            ];
            let cell = |ui: &mut Ui, r: usize, c: usize| {
                let (name, u) = &rows[r];
                let (t, color) = match c {
                    0 => return crate::widgets::icons::named_cell(ui, name, p.text),
                    1 => (format::percent(Some(u.percent)), p.text),
                    _ => (format::bytes(memory(u), false), p.muted),
                };
                columns::text(ui, RichText::new(t).color(color));
            };
            let id = |r: usize| egui::Id::unique(rows[r].1.pid);
            columns::Table::new(KEY, &cols).no_vscroll().selectable(&id).show(ui, sort, p, rows.len(), cell, |_, _| {});
        }
        _ => {}
    }
}
