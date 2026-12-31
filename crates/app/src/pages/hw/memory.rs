use super::{facts, fill_chart, series, HwPane};
use crate::format;
use crate::theme::Palette;
use crate::widgets::chart::fmt;
use egui::{RichText, Ui};
use procwatch_core::history::SystemHistory;
use procwatch_core::model::{ProcessRow, Snapshot};

pub fn header(snap: &Snapshot) -> (String, String) {
    // Installed, as Task Manager shows it: what the sticks hold, not the smaller amount the OS can use.
    let hw = procwatch_platform::memory_hardware();
    let mut sub = format::gigabytes(hw.installed.unwrap_or(snap.system.mem_total));
    if let Some(k) = hw.kind {
        sub = format!("{sub} {k}");
    }
    ("Memory".into(), sub)
}

pub fn pane(ui: &mut Ui, pane: HwPane, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let s = &snap.system;
    match pane {
        HwPane::Facts => {
            let pct = (s.mem_total > 0).then_some(s.mem_used as f32 / s.mem_total as f32 * 100.0);
            let hw = procwatch_platform::memory_hardware();
            let mut items = vec![
                ("In use", format!("{} ({})", format::gigabytes(s.mem_used), format::percent(pct))),
                ("Available", format::gigabytes(s.mem_total.saturating_sub(s.mem_used))),
                (
                    "Committed",
                    format!("{} / {}", format::gigabytes(s.mem_commit), format::gigabytes(s.mem_commit_limit)),
                ),
                ("Cached", format::gigabytes(s.mem_cached)),
                ("Paged pool", format::gigabytes(s.mem_paged_pool)),
                ("Non-paged pool", format::gigabytes(s.mem_nonpaged_pool)),
            ];
            // Facts the firmware doesn't report are left out rather than shown blank.
            if let Some(v) = hw.speed_mts {
                items.push(("Speed", format!("{v} MT/s")));
            }
            if let (Some(u), Some(t)) = (hw.slots_used, hw.slots_total) {
                items.push(("Slots used", format!("{u} of {t}")));
            }
            if let Some(f) = hw.form_factor {
                items.push(("Form factor", f.into()));
            }
            // Task Manager's definition: installed minus what the OS can use (firmware, devices).
            if let Some(i) = hw.installed {
                items.push(("Hardware reserved", format::gigabytes(i.saturating_sub(s.mem_total))));
            }
            facts(ui, "mem-facts", &items, p);
        }
        HwPane::MemInUse => fill_chart(
            ui,
            &format::gigabytes(s.mem_used),
            series(h, "mem/used"),
            Some(s.mem_total as f32),
            fmt::gigabytes,
            p,
        ),
        HwPane::MemCommitted => fill_chart(
            ui,
            &format::gigabytes(s.mem_commit),
            series(h, "mem/commit"),
            Some(s.mem_commit_limit as f32),
            fmt::gigabytes,
            p,
        ),
        HwPane::TopMemory => {
            use crate::widgets::columns;
            use crate::widgets::columns::Column;
            const KEY: &str = "hw:mem-top";
            let name = |r: &ProcessRow| match &r.role {
                Some(role) => format!("{} · {role}", r.name),
                None => r.name.clone(),
            };
            // Every process with a memory reading, biggest first by default; the table scrolls.
            let mut top: Vec<_> = snap.processes.iter().filter(|r| r.private_bytes.is_some()).collect();
            let sort = columns::sort(KEY, columns::SortState { col: 1, asc: false });
            top.sort_by(|a, b| match sort.col {
                0 => columns::by(columns::text_key(&name(a)), columns::text_key(&name(b)), sort.asc),
                _ => columns::by(a.private_bytes, b.private_bytes, sort.asc),
            });
            let cols = [
                columns::Col::text("Process", Column::remainder().at_least(100.0).clip(true)),
                columns::Col::num("Memory", Column::initial(90.0).at_least(70.0)),
            ];
            let cell = |ui: &mut Ui, i: usize, c: usize| {
                let r = top[i];
                if c == 0 {
                    // Named exactly as in the process list: icon, name, label, details on hover.
                    columns::cell_gap(ui);
                    crate::widgets::process_list::process_label(ui, r, false, None, p);
                } else {
                    columns::text(ui, RichText::new(format::bytes(r.private_bytes, false)).color(p.text));
                }
            };
            let id = |i: usize| egui::Id::unique((top[i].pid, top[i].start_time));
            columns::Table::new(KEY, &cols).selectable(&id).show(ui, sort, p, top.len(), cell, |_, _| {});
        }
        _ => {}
    }
}
