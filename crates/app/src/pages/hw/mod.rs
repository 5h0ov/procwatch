//! Hardware detail pages (CPU, Memory, GPU n, Disk n, Network n, Battery). Each page is a header
//! plus a board: every chart, fact list, core group and table is a tile you can move and resize.
//! One layout per kind of page ("gpu" is shared by GPU 0, GPU 1, ...), saved in settings.
pub mod battery;
pub mod cpu;
pub mod disk;
pub mod gpu;
pub mod memory;
pub mod net;

use crate::sidebar::Page;
use crate::theme::Palette;
use crate::widgets::board::{rows, Board, Frame};
use crate::widgets::chart;
use crate::widgets::text;
use egui::{RichText, Ui};
use egui_tiles::Tree;
use procwatch_core::history::{History, SystemHistory};
use procwatch_core::model::Snapshot;
use serde::{Deserialize, Serialize};

/// 60 s of history shown on the page charts (the store keeps 5 min).
pub const SLOTS: usize = 60;

/// Every tile any hardware page can show. Appended to only, so saved layouts keep loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HwPane {
    Facts,
    Utilisation,
    PerfCores,
    EffCores,
    AllCores,
    MemInUse,
    MemCommitted,
    TopMemory,
    Engines,
    GpuMemory,
    GpuTemp,
    GpuProcesses,
    DiskActive,
    DiskRead,
    DiskWrite,
    NetRecv,
    NetSend,
    BatteryRate,
    /// The fan cooling this CPU or GPU, as a dial; added only where there is one.
    Fan,
}

impl HwPane {
    pub fn title(self) -> &'static str {
        match self {
            HwPane::Facts => "",
            HwPane::Utilisation => "Utilisation",
            HwPane::PerfCores => "Performance cores",
            HwPane::EffCores => "Efficiency cores",
            HwPane::AllCores => "Logical processors",
            HwPane::MemInUse => "Memory in use",
            HwPane::MemCommitted => "Committed",
            // The table's own "Process / Memory" header says what it is.
            HwPane::TopMemory => "",
            HwPane::Engines => "Engines",
            HwPane::GpuMemory => "GPU memory",
            HwPane::GpuTemp => "Temperature",
            HwPane::GpuProcesses => "Processes using this GPU",
            HwPane::DiskActive => "Active time",
            HwPane::DiskRead => "Read",
            HwPane::DiskWrite => "Write",
            HwPane::NetRecv => "Receive",
            HwPane::NetSend => "Send",
            HwPane::BatteryRate => "Charge (+) / discharge (−) rate",
            HwPane::Fan => "Fan",
        }
    }
}

/// The kind of page, which picks the board layout.
pub fn layout_key(page: &Page) -> Option<&'static str> {
    Some(match page {
        Page::Cpu => "cpu",
        Page::Memory => "memory",
        Page::Gpu(_) => "gpu",
        Page::Disk(_) => "disk",
        Page::Nic(_) => "nic",
        Page::Battery => "battery",
        _ => return None,
    })
}

/// `hybrid`: the CPU page shows performance and efficiency cores separately only on hybrid CPUs.
pub fn default_tree(key: &str, hybrid: bool) -> Tree<HwPane> {
    use HwPane::*;
    // Rows of tiles side by side: (tiles with relative widths, relative row height).
    let layout = match key {
        "cpu" if hybrid => vec![
            (vec![(Facts, 1.0), (Utilisation, 1.4)], 1.1),
            (vec![(PerfCores, 1.0)], 1.0),
            (vec![(EffCores, 1.0)], 0.8),
        ],
        "cpu" => vec![(vec![(Facts, 1.0), (Utilisation, 1.4)], 1.0), (vec![(AllCores, 1.0)], 1.4)],
        "memory" => {
            vec![(vec![(Facts, 1.0), (MemInUse, 1.6)], 1.0), (vec![(MemCommitted, 1.6), (TopMemory, 1.0)], 1.0)]
        }
        "gpu" => vec![
            (vec![(Facts, 1.0), (Utilisation, 1.4)], 1.0),
            (vec![(Engines, 1.0)], 1.0),
            (vec![(GpuMemory, 1.0), (GpuTemp, 1.0), (GpuProcesses, 1.0)], 0.9),
        ],
        "disk" => vec![(vec![(Facts, 1.0), (DiskActive, 1.4)], 1.0), (vec![(DiskRead, 1.0), (DiskWrite, 1.0)], 1.0)],
        "nic" => vec![(vec![(Facts, 1.0)], 0.6), (vec![(NetRecv, 1.0), (NetSend, 1.0)], 1.0)],
        _ => vec![(vec![(Facts, 1.0), (BatteryRate, 1.4)], 1.0)],
    };
    rows(&format!("hw-{key}"), layout)
}

pub fn load(key: &str, json: Option<&str>, hybrid: bool) -> Board<HwPane> {
    Board::load(json, || default_tree(key, hybrid), |_| true)
}

/// Header above the board, then the board. Returns true when the layout should be saved.
pub fn show(
    ui: &mut Ui,
    page: &Page,
    board: &mut Board<HwPane>,
    snap: &Snapshot,
    h: &SystemHistory,
    p: Palette,
) -> bool {
    let (title, subtitle) = match page {
        Page::Cpu => cpu::header(snap),
        Page::Memory => memory::header(snap),
        Page::Gpu(id) => gpu::header(id, snap),
        Page::Disk(id) => disk::header(id, snap),
        Page::Nic(id) => net::header(id, snap),
        _ => battery::header(snap),
    };
    ui.horizontal(|ui| {
        text::title(ui, &title, p);
        ui.add_space(8.0);
        ui.label(RichText::new(subtitle).size(13.0).color(p.muted));
    });
    ui.add_space(10.0);
    let present = match page {
        Page::Gpu(id) => snap.hardware.gpus.iter().any(|g| &g.id == id),
        Page::Disk(id) => snap.hardware.disks.iter().any(|d| &d.id == id),
        Page::Nic(id) => snap.hardware.nics.iter().any(|n| &n.id == id),
        Page::Battery => snap.hardware.battery.is_some(),
        _ => true,
    };
    if !present {
        ui.label(RichText::new("This device is no longer present.").color(p.muted));
        return false;
    }
    // A fan card appears on the page whose part it cools, once there's a fan to show (or one
    // that needs administrator); saved layouts get it added rather than reset.
    let fan = fan_for(page, snap);
    if fan.is_some() {
        board.add_missing(&[HwPane::Fan], true);
    }
    // Every GPU shares one layout, but only a graphics card has a fan.
    let fanless = matches!(page, Page::Gpu(id)
        if snap.hardware.gpus.iter().any(|g| &g.id == id && g.kind != procwatch_core::hardware::GpuKind::Discrete));
    board.set_shown(&HwPane::Fan, !fanless);
    board.ui(ui, p, &|pane| Frame::Titled(pane.title().into()), &mut |ui, pane| {
        if *pane == HwPane::Fan {
            fan_pane(ui, fan, page, snap, p);
            return false;
        }
        match page {
            Page::Cpu => cpu::pane(ui, *pane, snap, h, p),
            Page::Memory => memory::pane(ui, *pane, snap, h, p),
            Page::Gpu(id) => gpu::pane(ui, *pane, id, snap, h, p),
            Page::Disk(id) => disk::pane(ui, *pane, id, snap, h, p),
            Page::Nic(id) => net::pane(ui, *pane, id, snap, h, p),
            _ => battery::pane(ui, *pane, snap, h, p),
        }
        false
    })
}

/// What a page's fan card has to show.
#[derive(Clone, Copy)]
enum Fan<'a> {
    /// The fan's sensor id, speed, top speed if the hardware reports one, and the reader's note on
    /// what the number is (shown on hover).
    Rpm(&'a str, f32, Option<f32>, Option<&'static str>),
    /// Graphics cards' own drivers report a share of full speed instead (desktop NVIDIA, AMD).
    Percent(u32),
    /// The PC has fan speeds, but only for an administrator.
    NeedsAdmin,
}

fn fan_for<'a>(page: &Page, snap: &'a Snapshot) -> Option<Fan<'a>> {
    use procwatch_core::hardware::{GpuKind, FAN_CPU, FAN_GPU};
    let hw = &snap.hardware;
    let fan = |id: &str| {
        hw.sensors.iter().find(|s| s.id == id).and_then(|s| Some(Fan::Rpm(s.id.as_str(), s.value?, s.max, s.note)))
    };
    let (rpm, percent) = match page {
        Page::Cpu => (fan(FAN_CPU), None),
        // A laptop's "GPU fan" cools the graphics card, not the integrated one.
        Page::Gpu(id) => match hw.gpus.iter().find(|g| &g.id == id) {
            Some(g) if g.kind == GpuKind::Discrete => (fan(FAN_GPU), g.fan_percent),
            _ => return None,
        },
        _ => return None,
    };
    rpm.or(percent.map(Fan::Percent)).or(hw.fans_need_admin.then_some(Fan::NeedsAdmin))
}

/// The fan dial, filling its tile. A fan that's gone (procwatch no longer elevated) says so.
fn fan_pane(ui: &mut Ui, fan: Option<Fan>, page: &Page, snap: &Snapshot, p: Palette) {
    let rect = ui.available_rect_before_wrap();
    match fan {
        Some(Fan::Rpm(id, v, max, note)) => crate::widgets::gauge::fan_dial(ui, rect, id, v, max, note, "", p),
        Some(Fan::Percent(v)) => {
            crate::widgets::gauge::dial(ui, rect, v as f32, 100.0, &format!("{v}%"), "of full speed", "", p)
        }
        Some(Fan::NeedsAdmin) => {
            ui.add(egui::Label::new(RichText::new("Fan speed needs administrator.").color(p.text)).wrap());
            ui.add_space(6.0);
            // Come back to this same page after the restart (`--open` names: cpu, gpu0, gpu1…).
            let open = match page {
                Page::Gpu(id) => snap.hardware.gpus.iter().find(|g| &g.id == id).map(|g| format!("gpu{}", g.index)),
                _ => None,
            };
            crate::pages::settings::restart_as_admin_button(ui, open.as_deref().unwrap_or("cpu"));
        }
        None => {
            ui.label(RichText::new("No fan reading right now.").color(p.muted));
        }
    }
}

/// A chart filling its tile, with the current value at the top right.
pub fn fill_chart(
    ui: &mut Ui,
    value: &str,
    series: Option<&History<Option<f32>>>,
    max: Option<f32>,
    fmt: fn(f32) -> String,
    p: Palette,
) {
    fill_chart_or(ui, value, series, max, fmt, "No data", p)
}

/// `fill_chart` saying `empty` while the series has nothing to draw (why there's nothing, where
/// that's known: a full battery on the charger has no rate).
#[allow(clippy::too_many_arguments)]
pub fn fill_chart_or(
    ui: &mut Ui,
    value: &str,
    series: Option<&History<Option<f32>>>,
    max: Option<f32>,
    fmt: fn(f32) -> String,
    empty: &'static str,
    p: Palette,
) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
        ui.label(RichText::new(value).size(12.5).color(p.text));
    });
    let size = egui::vec2(ui.available_width(), ui.available_height().max(40.0));
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let vals = || series.into_iter().flat_map(|h| h.iter());
    // The scale follows only the points on screen; history kept beyond the chart's window would
    // otherwise hold an old peak (or a charge that's long gone) in the scale.
    let skip = vals().count().saturating_sub(SLOTS);
    let shown = || vals().skip(skip);
    // Series that go negative (battery discharge) get a scale reaching below zero, so they're
    // drawn instead of flat on the floor; one that's only ever negative tops out at zero.
    let lowest = shown().flatten().fold(0.0, f32::min);
    let max = match max {
        Some(m) => m,
        None if lowest < 0.0 => shown().flatten().fold(0.0, f32::max) * 1.1,
        None => chart::auto_max(shown(), 1.0),
    };
    let o = chart::Opts { min: lowest * 1.1, empty, ..chart::Opts::new(fmt) };
    chart::line(ui, rect, vals(), max, p.accent, p, SLOTS, o);
}

pub type SmallChart<'a> = (String, String, Option<&'a History<Option<f32>>>);

/// Small charts in a wrapping grid, e.g. one per CPU core or GPU engine.
pub fn small_charts(ui: &mut Ui, items: &[SmallChart], max: f32, fmt: fn(f32) -> String, p: Palette) {
    if items.is_empty() {
        return;
    }
    // As many columns as fit at ~150 px, then stretch them to fill the width and the rows to fill
    // the height, so the tile has no empty band on the right or bottom.
    let gap = 12.0; // exact: item spacing is zeroed in each row below
    let avail = ui.available_width();
    let max_cols = (((avail + gap) / (150.0 + gap)).floor() as usize).clamp(1, items.len());
    // Balance the rows (8 items in 5 columns → 4 + 4, not 5 + 3) so no row has a gap at the end.
    let cols = items.len().div_ceil(items.len().div_ceil(max_cols));
    // Width per item in a row of `n` (the last row may be shorter; its items stretch to fill too).
    let width_for = |n: usize| ((avail - gap * (n - 1) as f32) / n as f32 - 1.0).max(60.0);
    let n_rows = items.len().div_ceil(cols);
    let label_h = 20.0;
    let chart_h = ((ui.available_height() - n_rows as f32 * (label_h + 10.0)) / n_rows as f32).clamp(40.0, 220.0);
    for row in items.chunks(cols) {
        let w = width_for(row.len());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, (label, value, series)) in row.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label).size(11.5).color(p.muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(value).size(11.5).color(p.text));
                        });
                    });
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, chart_h), egui::Sense::hover());
                    chart::line(
                        ui,
                        rect,
                        series.iter().flat_map(|h| h.iter()),
                        max,
                        p.accent,
                        p,
                        SLOTS,
                        chart::Opts::new(fmt),
                    );
                });
                if i + 1 < row.len() {
                    ui.add_space(gap);
                }
            }
        });
        ui.add_space(6.0);
    }
}

/// Two-column facts ("Base speed  2.61 GHz"), in as many column pairs as fit.
pub fn facts(ui: &mut Ui, id: &str, items: &[(&str, String)], p: Palette) {
    // Fewest label/value column pairs that fit every row in the tile's height, as long as they also
    // fit its width (`PAIR_W` per pair). Only a tile too small for that scrolls.
    const ROW_H: f32 = 35.0;
    // A label ("Average response time") and a short value; at 260 a tile with room for two
    // pairs got one, and a long list (disk health) ran past the bottom.
    const PAIR_W: f32 = 220.0;
    let max_pairs = ((ui.available_width() / PAIR_W).floor() as usize).clamp(1, items.len().max(1));
    let rows_fit = ((ui.available_height() / ROW_H).floor() as usize).max(1);
    let pairs = items.len().div_ceil(rows_fit).clamp(1, max_pairs);
    // A narrow tile gives up the space between columns before it cuts off values. Decided from the
    // labels, which don't change, so nothing shifts as the numbers do.
    const VALUE_W: f32 = 120.0;
    let width_of =
        |k: &str| ui.painter().layout_no_wrap(k.to_owned(), egui::FontId::proportional(12.5), p.muted).size().x;
    let labels: f32 =
        (0..pairs).map(|c| items.iter().skip(c).step_by(pairs).map(|(k, _)| width_of(k)).fold(0.0, f32::max)).sum();
    let roomy = labels + pairs as f32 * (VALUE_W + 28.0) <= ui.available_width();
    let gap = if roomy { 28.0 } else { 10.0 };
    // The scroll is what the comment above promises: without it, rows past the tile's bottom (a
    // disk's health and temperature) were cut off with nothing to say they were there.
    egui::ScrollArea::vertical().id_salt(id).auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new(id).num_columns(pairs * 2).spacing([gap, 8.0]).show(ui, |ui| {
            for row in items.chunks(pairs) {
                for (k, v) in row {
                    ui.label(RichText::new(*k).size(12.5).color(p.muted));
                    ui.label(RichText::new(v).size(13.5).color(p.text));
                }
                ui.end_row();
            }
        });
    });
}

pub fn series<'a>(h: &'a SystemHistory, name: &str) -> Option<&'a History<Option<f32>>> {
    h.devices.get(name)
}
