//! A physical disk's page: facts as Task Manager lists them, then active time, read and write charts.
use super::{facts, fill_chart, series, HwPane};
use crate::format;
use crate::theme::Palette;
use crate::widgets::chart::fmt;
use egui::Ui;
use procwatch_core::hardware::{Disk, HealthGap};
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;

fn find<'a>(id: &str, snap: &'a Snapshot) -> Option<&'a Disk> {
    snap.hardware.disks.iter().find(|d| d.id == id)
}

/// "SSD (NVMe)", as Task Manager's subtitle names a drive.
fn kind(d: &Disk) -> Option<String> {
    match (d.media, d.bus) {
        (Some(m), Some(b)) => Some(format!("{m} ({b})")),
        (m, b) => m.or(b).map(String::from),
    }
}

pub fn header(id: &str, snap: &Snapshot) -> (String, String) {
    let title = format!("Disk {}", id.trim_start_matches("disk"));
    let sub = find(id, snap)
        .map(|d| format!("{} · {}", d.name, kind(d).unwrap_or_else(|| "Disk".into())))
        .unwrap_or_default();
    (title, sub)
}

fn yes_no(v: bool) -> String {
    if v { "Yes" } else { "No" }.into()
}

pub fn pane(ui: &mut Ui, pane: HwPane, id: &str, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let Some(d) = find(id, snap) else { return };
    match pane {
        HwPane::Facts => {
            let mut items = vec![
                ("Active time", format::percent(d.active_percent)),
                ("Read", format::rate(d.read_bps)),
                ("Write", format::rate(d.write_bps)),
            ];
            // Facts this drive or OS doesn't report are left out rather than shown blank.
            if let Some(ms) = d.response_ms {
                items.push(("Average response time", format!("{ms:.1} ms")));
            }
            if let Some(c) = d.capacity {
                items.push(("Capacity", format::disk_size(Some(c))));
            }
            if let Some(f) = d.formatted.filter(|&f| f > 0) {
                items.push(("Formatted", format::disk_size(Some(f))));
            }
            if let Some(v) = d.system_disk {
                items.push(("System disk", yes_no(v)));
            }
            if let Some(v) = d.page_file {
                items.push(("Page file", yes_no(v)));
            }
            if let Some(m) = d.media {
                items.push(("Type", m.into()));
            }
            if let Some(b) = d.bus {
                items.push(("Interface", b.into()));
            }
            if let Some(v) = d.external {
                items.push(("External", yes_no(v)));
            }
            if let Some(f) = &d.firmware {
                items.push(("Firmware", f.clone()));
            }
            if let Some(t) = d.temp_c {
                items.push(("Temperature", format!("{t:.0} °C")));
            }
            // The drive's own wear count, phrased as what's left (as CrystalDiskInfo does).
            if let Some(u) = d.life_used_percent {
                items.push(("Health", format!("{}% life left", 100u8.saturating_sub(u))));
            }
            if let Some(g) = d.health_gap {
                items.push(("Health", g.label().into()));
            }
            // Decimal TB: drives are rated for endurance that way ("300 TBW").
            if let Some(w) = d.written_bytes {
                items.push(("Written", format!("{:.1} TB", w as f64 / 1e12)));
            }
            if let Some(h) = d.power_on_hours {
                items.push(("Powered on", format!("{} hours", format::thousands(h))));
            }
            if d.health_gap == Some(HealthGap::NeedsAdmin) && procwatch_platform::caps().can_elevate {
                // Under the facts, with its own strip of the tile so they never cover it.
                let size = egui::vec2(ui.available_width(), (ui.available_height() - 36.0).max(35.0));
                ui.allocate_ui(size, |ui| facts(ui, "disk-facts", &items, p));
                crate::pages::settings::restart_as_admin_button(ui, id);
            } else {
                facts(ui, "disk-facts", &items, p);
            }
        }
        HwPane::DiskActive => {
            let s = series(h, &format!("disk:{id}/active"));
            fill_chart(ui, &format::percent(d.active_percent), s, Some(100.0), fmt::percent, p)
        }
        HwPane::DiskRead => {
            fill_chart(ui, &format::rate(d.read_bps), series(h, &format!("disk:{id}/read")), None, fmt::rate, p)
        }
        HwPane::DiskWrite => {
            fill_chart(ui, &format::rate(d.write_bps), series(h, &format!("disk:{id}/write")), None, fmt::rate, p)
        }
        _ => {}
    }
}
