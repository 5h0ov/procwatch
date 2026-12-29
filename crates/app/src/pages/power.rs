//! Power: what the machine draws now and over time, which apps used the energy, and how the
//! per-app numbers are estimated. Tiles on a board like every other page.
use crate::format;
use crate::pages::hw::gpu::off_or;
use crate::theme::Palette;
use crate::widgets::board::{rows, Board, Frame};
use crate::widgets::chart;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::hardware::GpuKind;
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;
use procwatch_core::power::{system_totals, EnergyLedger};
use std::collections::HashMap;

pub const LAYOUT_KEY: &str = "power";

#[derive(Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, Debug)]
pub enum Tile {
    Now,
    OverTime,
    Apps,
    Method,
}

impl Tile {
    fn title(self) -> &'static str {
        match self {
            Tile::Now => "Now",
            Tile::OverTime => "Over time",
            Tile::Apps => "",
            Tile::Method => "How per-app power is estimated",
        }
    }
}

#[derive(Default)]
pub struct PowerPage {
    board: Option<Board<Tile>>,
}

impl PowerPage {
    /// Returns true when the layout changed and should be saved.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        saved: Option<&str>,
        snap: &Snapshot,
        h: &SystemHistory,
        ledger: &EnergyLedger,
        p: Palette,
    ) -> bool {
        text::title(ui, "Power", p);
        ui.add_space(10.0);
        let board = self.board.get_or_insert_with(|| Board::load(saved, default_tree, |_| true));
        board.ui(ui, p, &|t: &Tile| Frame::Titled(t.title().into()), &mut |ui, t| {
            match t {
                Tile::Now => now(ui, snap, ledger, p),
                Tile::OverTime => over_time(ui, h, p),
                Tile::Apps => apps(ui, snap, ledger, p),
                Tile::Method => method(ui, p),
            }
            false
        })
    }

    pub fn json(&self) -> Option<String> {
        self.board.as_ref().and_then(|b| b.json())
    }

    pub fn reset(&mut self) {
        self.board = None;
    }
}

/// Now and the chart side by side on top; the app ranking (the biggest) and the method below.
fn default_tree() -> egui_tiles::Tree<Tile> {
    rows(
        "power",
        vec![(vec![(Tile::Now, 1.0), (Tile::OverTime, 1.6)], 1.0), (vec![(Tile::Apps, 1.6), (Tile::Method, 1.0)], 1.3)],
    )
}

/// Label on the left, value on the right edge of the tile.
fn line(ui: &mut Ui, label: &str, value: String, strong: bool, p: Palette) {
    let color = if strong { p.text } else { p.muted };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
    let font = egui::TextStyle::Body.resolve(ui.style());
    let value = ui.painter().layout_no_wrap(value, font.clone(), color);
    // A long label (GPU names) is cut with "…" so it never runs into the value.
    let mut job = egui::text::LayoutJob::simple_singleline(label.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - value.size().x - 12.0).max(20.0));
    let label = ui.painter().layout_job(job);
    ui.painter().galley(rect.left_center() - egui::vec2(0.0, label.size().y / 2.0), label, color);
    ui.painter().galley(rect.right_center() - egui::vec2(value.size().x, value.size().y / 2.0), value, color);
}

fn now(ui: &mut Ui, snap: &Snapshot, ledger: &EnergyLedger, p: Palette) {
    let (total, idle) = system_totals(&snap.power, &snap.hardware.gpus);
    // Scrolls when the tile is smaller than its rows, instead of cutting the last ones off.
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        line(ui, "Total (CPU and GPUs)", format::watts(total), true, p);
        line(ui, "CPU package", format::watts(snap.power.package_w), true, p);
        line(ui, "    cores", format::watts(snap.power.cores_w), false, p);
        // Left out on PCs without one, where it could only ever be a dash.
        if snap.power.igpu_w.is_some() || snap.hardware.gpus.iter().any(|g| g.kind == GpuKind::Integrated) {
            line(ui, "    integrated graphics", format::watts(snap.power.igpu_w), false, p);
        }
        for g in snap.hardware.gpus.iter().filter(|g| g.kind == GpuKind::Discrete) {
            line(ui, &format!("{} · {}", g.label(), g.name), off_or(g, format::watts(g.power_w)), true, p);
        }
        line(ui, "System idle (baseline)", format::watts(idle), false, p);
        // A UPS's draw covers everything plugged into it (monitors too), not this PC: left out.
        if let Some(b) = snap.hardware.battery.as_ref().filter(|b| !b.ups) {
            match b.rate_w {
                Some(r) if r < 0.0 => {
                    line(ui, "Battery discharge (whole laptop)", format::watts(Some(-r)), true, p);
                    // The battery covers everything; the gap is the screen, storage, Wi-Fi and the rest.
                    if let Some(t) = total {
                        line(ui, "    rest of the laptop", format::watts(Some((-r - t).max(0.0))), false, p);
                    }
                }
                _ => line(ui, "Battery", "plugged in".into(), false, p),
            }
        }
        line(ui, "Energy since procwatch started", wh(ledger.total_wh), true, p);
        line(ui, "    of which idle", wh(ledger.idle_wh), false, p);
        if snap.hardware.gpus.iter().any(|g| g.kind == GpuKind::Discrete && !g.powered_off && g.power_w.is_none()) {
            ui.add_space(6.0);
            ui.label(
                RichText::new("A dash means this GPU's driver doesn't report power to other apps.")
                    .size(12.0)
                    .color(p.muted),
            );
        }
    });
}

fn wh(v: f64) -> String {
    if v < 1.0 {
        format!("{:.0} mWh", v * 1000.0)
    } else {
        format!("{v:.2} Wh")
    }
}

fn over_time(ui: &mut Ui, h: &SystemHistory, p: Palette) {
    let (Some(total), idle) = (h.devices.get("power/total"), h.devices.get("power/idle")) else {
        ui.label(RichText::new("No power sensor is readable on this machine.").color(p.muted));
        return;
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new("Total").color(p.accent));
        ui.label(RichText::new("  Idle baseline").color(p.muted));
    });
    let rect = ui.available_rect_before_wrap().shrink2(egui::vec2(0.0, 2.0));
    let max = chart::auto_max(total.iter(), 5.0);
    chart::line(ui, rect, total.iter(), max, p.accent, p, 120, chart::Opts::new(chart::fmt::watts));
    if let Some(idle) = idle {
        chart::trace(ui, rect, idle.iter(), max, p.muted, 120);
    }
    ui.allocate_rect(rect, egui::Sense::hover());
}

fn apps(ui: &mut Ui, snap: &Snapshot, ledger: &EnergyLedger, p: Palette) {
    use crate::widgets::columns;
    use crate::widgets::columns::Column;
    // Current watts per app, summing its processes.
    let mut now: HashMap<&str, f32> = HashMap::new();
    for r in &snap.processes {
        if let Some(w) = r.power_watts {
            *now.entry(r.name.as_str()).or_default() += w;
        }
    }
    let mut list: Vec<(&str, f64)> =
        ledger.by_app.iter().filter(|(n, _)| crate::app::debug::shown(n)).map(|(n, &e)| (n.as_str(), e)).collect();
    if list.is_empty() {
        ui.label(RichText::new("Collecting. Energy per app appears after a few seconds.").color(p.muted));
        return;
    }
    let cols = [
        columns::Col::text("App", Column::remainder().at_least(120.0).clip(true)),
        columns::Col::num("Now", Column::initial(80.0).at_least(64.0)),
        columns::Col::num("This session", Column::initial(96.0).at_least(72.0)),
    ];
    // Most energy this session first; ties by name.
    let sort = columns::sort("power", columns::SortState { col: 2, asc: false });
    list.sort_by(|a, b| {
        match sort.col {
            0 => columns::by(columns::text_key(a.0), columns::text_key(b.0), sort.asc),
            1 => columns::by(now.get(a.0), now.get(b.0), sort.asc),
            _ => columns::by(Some(a.1), Some(b.1), sort.asc),
        }
        .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    let cell = |ui: &mut Ui, r: usize, c: usize| {
        let (name, energy) = list[r];
        let (t, color) = match c {
            0 => (name.to_string(), p.text),
            1 => (format::watts(now.get(name).copied()), p.text),
            _ => (wh(energy), p.muted),
        };
        columns::text(ui, RichText::new(t).color(color));
    };
    columns::Table::new("power", &cols).header_height(22.0).row_height(26.0).show(
        ui,
        sort,
        p,
        list.len(),
        cell,
        |_, _| {},
    );
}

fn method(ui: &mut Ui, p: Palette) {
    let text = "No computer measures power per program, so per-app watts are an estimate. \
        The totals are real readings: the CPU's own power meter (RAPL) and each GPU's driver.\n\n\
        procwatch learns what the machine draws when idle (the lowest readings of the last ten minutes). \
        Only power above that is shared between apps: CPU power by how much CPU time each uses, \
        each GPU's power by how much of that GPU each uses. Apps plus idle add up to the total.\n\n\
        The busiest app tends to read high: it also gets most of the cost of keeping the chip \
        awake, which apps share. Use it to see which apps cost the most, not as a meter. Screen, storage and Wi-Fi aren't included; on battery, the discharge \
        rate shows the whole laptop.";
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.label(RichText::new(text).color(p.muted));
    });
}
