//! Sensors: every temperature, power, clock and fan reading the app has, grouped by where it comes
//! from, with the current value, minimum and maximum since procwatch started, and a small chart.
//! Each group is a tile on a board, so groups can be moved and resized like everything else.
use crate::format;
use crate::theme::Palette;
use crate::widgets::board::{rows, Board, Frame};
use crate::widgets::chart;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::hardware::{GpuKind, SensorKind};
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;
use std::collections::HashMap;
use std::time::Instant;

pub const LAYOUT_KEY: &str = "sensors";

/// One row in a group.
struct Reading {
    id: String,
    label: String,
    kind: SensorKind,
    value: Option<f32>,
    /// History series name (see `collector::device_series`).
    series: String,
    /// The reading's top, when the hardware reports it (fans: their dial's scale).
    max: Option<f32>,
    /// What the number is, from its reader (`Sensor::note`).
    note: Option<&'static str>,
}

/// Whether this machine has any reading to show (the sidebar hides Sensors otherwise).
pub fn has_readings(snap: &Snapshot) -> bool {
    !groups(snap).is_empty()
}

/// Groups in display order, each `(title, readings)`.
fn groups(snap: &Snapshot) -> Vec<(String, Vec<Reading>)> {
    let hw = &snap.hardware;
    let r = |id: String, label: &str, kind, value, series: String| Reading {
        id,
        label: label.into(),
        kind,
        value,
        series,
        max: None,
        note: None,
    };
    let mut out = Vec::new();

    let mut cpu = vec![
        r("cpu/temp".into(), "Package temperature", SensorKind::TemperatureC, hw.cpu.package_temp_c, "cpu/temp".into()),
        r("power/package".into(), "Package power", SensorKind::Watts, snap.power.package_w, "power/package".into()),
        r("power/cores".into(), "Cores power", SensorKind::Watts, snap.power.cores_w, "power/cores".into()),
        r("power/igpu".into(), "Integrated graphics power", SensorKind::Watts, snap.power.igpu_w, "power/igpu".into()),
    ];
    for (i, c) in hw.cpu.cores.iter().enumerate() {
        cpu.push(r(
            format!("cpu/{i}/mhz"),
            &format!("CPU {i} clock"),
            SensorKind::Mhz,
            c.mhz.map(|m| m as f32),
            format!("cpu/{i}/mhz"),
        ));
    }
    out.push(("CPU".to_string(), cpu));

    for g in hw.gpus.iter().filter(|g| g.kind != GpuKind::Npu) {
        let id = &g.id;
        out.push((
            format!("{} · {}", g.label(), g.name),
            vec![
                r(
                    format!("gpu:{id}/temp"),
                    "Temperature",
                    SensorKind::TemperatureC,
                    g.temp_c,
                    format!("gpu:{id}/temp"),
                ),
                r(format!("gpu:{id}/power"), "Power", SensorKind::Watts, g.power_w, format!("gpu:{id}/power")),
                r(format!("gpu:{id}/core"), "Core clock", SensorKind::Mhz, g.core_mhz.map(|m| m as f32), String::new()),
                r(format!("gpu:{id}/mem"), "Memory clock", SensorKind::Mhz, g.mem_mhz.map(|m| m as f32), String::new()),
                r(format!("gpu:{id}/fan"), "Fan", SensorKind::Percent, g.fan_percent.map(|f| f as f32), String::new()),
            ],
        ));
    }

    let zones: Vec<Reading> = hw
        .sensors
        .iter()
        .filter(|s| s.source == "ACPI")
        .map(|s| r(s.id.clone(), &s.label, s.kind, s.value, format!("sensor:{}", s.id)))
        .collect();
    if !zones.is_empty() {
        out.push(("ACPI thermal zones (firmware, not CPU)".to_string(), zones));
    }
    let fans: Vec<Reading> = hw
        .sensors
        .iter()
        .filter(|s| s.kind == SensorKind::Rpm)
        .map(|s| Reading {
            max: s.max,
            note: s.note,
            ..r(s.id.clone(), &s.label, s.kind, s.value, format!("sensor:{}", s.id))
        })
        .collect();
    if !fans.is_empty() || hw.fans_need_admin {
        out.push((FANS.to_string(), fans));
    }
    // The charge level too, not only the rate: a full battery on the charger has no rate at all,
    // and the card then claimed there was no battery.
    if let Some(b) = &hw.battery {
        out.push((
            if b.ups { "UPS" } else { "Battery" }.to_string(),
            vec![
                r("battery/percent".into(), "Charge", SensorKind::Percent, b.percent, "battery/percent".into()),
                r("battery/rate".into(), "Charge / discharge rate", SensorKind::Watts, b.rate_w, "battery/rate".into()),
            ],
        ));
    }
    // Hide readings this machine doesn't have at all.
    for (_, readings) in &mut out {
        readings.retain(|x| x.value.is_some());
    }
    // Fans stay when they need administrator: the card says so and offers the restart.
    out.retain(|(t, readings)| !readings.is_empty() || (t == FANS && hw.fans_need_admin));
    out
}

const FANS: &str = "Fans";

/// The Fans card: a dial per fan, then the usual table (min, max, chart). Without administrator
/// rights it explains why there's nothing and offers the restart.
fn fans_card(ui: &mut Ui, readings: &[Reading], extremes: &HashMap<String, (f32, f32)>, h: &SystemHistory, p: Palette) {
    if readings.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("Fan speeds need administrator on this PC.").color(p.text));
        ui.label(
            RichText::new("They come from the laptop's firmware, which only answers administrators.")
                .size(12.0)
                .color(p.muted),
        );
        ui.add_space(6.0);
        crate::pages::settings::restart_as_admin_button(ui, "sensors");
        return;
    }
    // Each dial on its own fan's scale (fans differ: a GPU fan often spins faster).
    let n = readings.len() as f32;
    let dial_w = ((ui.available_width() - 12.0 * (n - 1.0)) / n).min(220.0);
    ui.horizontal(|ui| {
        for x in readings {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(dial_w, dial_w * 0.95), egui::Sense::hover());
            crate::widgets::gauge::fan_dial(ui, rect, &x.id, x.value.unwrap_or(0.0), x.max, x.note, &x.label, p);
        }
    });
    ui.add_space(8.0);
    table(ui, FANS, readings, extremes, h, p);
}

fn fmt(kind: SensorKind, v: Option<f32>) -> String {
    match kind {
        SensorKind::TemperatureC => format::celsius(v),
        SensorKind::Watts => format::watts(v),
        SensorKind::Mhz => format::mhz(v.map(|m| m as u32)),
        SensorKind::Percent => format::percent(v),
        SensorKind::Rpm => v.map_or(format::DASH.into(), |r| format!("{r:.0} RPM")),
    }
}

#[derive(Default)]
pub struct SensorsPage {
    board: Option<Board<String>>,
    /// Min and max of each reading since procwatch started.
    extremes: HashMap<String, (f32, f32)>,
    seen: Option<Instant>,
}

impl SensorsPage {
    /// Returns true when the layout changed and should be saved.
    pub fn ui(&mut self, ui: &mut Ui, saved: Option<&str>, snap: &Snapshot, h: &SystemHistory, p: Palette) -> bool {
        let groups = groups(snap);
        if self.seen != Some(snap.taken_at) {
            self.seen = Some(snap.taken_at);
            for (_, readings) in &groups {
                for x in readings {
                    if let Some(v) = x.value {
                        let e = self.extremes.entry(x.id.clone()).or_insert((v, v));
                        e.0 = e.0.min(v);
                        e.1 = e.1.max(v);
                    }
                }
            }
        }
        text::title(ui, "Sensors", p);
        ui.add_space(10.0);
        let titles: Vec<String> = groups.iter().map(|g| g.0.clone()).collect();
        let board = self.board.get_or_insert_with(|| Board::load(saved, || default_tree(&titles), |_| true));
        board.add_missing(&titles, false);
        let extremes = &self.extremes;
        board.ui(ui, p, &|title: &String| Frame::Titled(title.clone()), &mut |ui, title| {
            match groups.iter().find(|g| &g.0 == title) {
                Some((_, readings)) if title == FANS => fans_card(ui, readings, extremes, h, p),
                Some((_, readings)) => table(ui, title, readings, extremes, h, p),
                None => {
                    text::empty(ui, "Not present on this machine.", p);
                }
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

/// CPU on its own row (it has the most readings), the other groups side by side below.
fn default_tree(titles: &[String]) -> egui_tiles::Tree<String> {
    let mut layout = Vec::new();
    if let Some(first) = titles.first() {
        layout.push((vec![(first.clone(), 1.0)], 2.2));
    }
    if titles.len() > 1 {
        layout.push((titles[1..].iter().map(|t| (t.clone(), 1.0)).collect(), 0.8));
    }
    rows("sensors", layout)
}

/// Sensor name, now, min, max and a chart that takes the remaining width. Narrow tiles drop the
/// min/max columns instead of clipping them; very narrow ones drop the chart too. Each group is its
/// own table, sorted and reordered on its own.
fn table(
    ui: &mut Ui,
    title: &str,
    readings: &[Reading],
    extremes: &HashMap<String, (f32, f32)>,
    h: &SystemHistory,
    p: Palette,
) {
    use crate::widgets::columns;
    use crate::widgets::columns::Column;
    let w = ui.available_width();
    let show_extremes = w >= 330.0;
    let show_chart = w >= 250.0;
    let key = format!("sensors:{title}");
    let range = |x: &Reading| extremes.get(&x.id).map_or((None, None), |&(a, b)| (Some(a), Some(b)));
    // Until a header is clicked, the readings keep their natural order (package first, then cores
    // in number order), which no column sort reproduces. `usize::MAX` = no column.
    let natural = columns::SortState { col: usize::MAX, asc: true };
    let sort = columns::sort(&key, natural);
    let sort = sort.while_shown(show_extremes || !matches!(sort.col, 2 | 3), natural);
    let mut rows: Vec<&Reading> = readings.iter().collect();
    if sort.col < 4 {
        rows.sort_by(|a, b| match sort.col {
            0 => columns::by(columns::text_key(&a.label), columns::text_key(&b.label), sort.asc),
            1 => columns::by(a.value, b.value, sort.asc),
            2 => columns::by(range(a).0, range(b).0, sort.asc),
            _ => columns::by(range(a).1, range(b).1, sort.asc),
        });
    }
    // Narrow tiles hide Min and Max but keep their places in the saved order. The chart stays
    // last, unnamed.
    // In the narrowest tiles the name gives way first: it's readable on hover, the value isn't.
    let name = if show_chart { Column::initial(170.0).at_least(90.0) } else { Column::remainder().at_least(28.0) };
    let cols = [
        columns::Col::text("Sensor", name.clip(true)),
        columns::Col::num("Now", Column::initial(76.0).at_least(58.0)),
        columns::Col::num("Min", Column::initial(70.0).at_least(56.0)).shown(show_extremes),
        columns::Col::num("Max", Column::initial(70.0).at_least(56.0)).shown(show_extremes),
        columns::Col::pinned(Column::remainder().at_least(40.0)).shown(show_chart),
    ];
    let cell = |ui: &mut Ui, r: usize, c: usize| {
        let x = rows[r];
        let (lo, hi) = range(x);
        let (v, color) = match c {
            0 => {
                columns::text(ui, RichText::new(&x.label).color(p.text));
                return;
            }
            1 => (x.value, p.text),
            2 => (lo, p.muted),
            3 => (hi, p.muted),
            _ => {
                let rect = ui.max_rect().shrink2(egui::vec2(0.0, 4.0));
                if let Some(series) = (!x.series.is_empty()).then(|| h.devices.get(&x.series)).flatten() {
                    let max = chart::auto_max(series.iter(), 1.0);
                    let unit = match x.kind {
                        SensorKind::TemperatureC => chart::fmt::celsius,
                        SensorKind::Watts => chart::fmt::watts,
                        SensorKind::Mhz => chart::fmt::mhz,
                        SensorKind::Percent => chart::fmt::percent,
                        SensorKind::Rpm => chart::fmt::rpm,
                    };
                    chart::line(ui, rect, series.iter(), max, p.accent, p, 60, chart::Opts::new(unit));
                }
                return;
            }
        };
        columns::text(ui, RichText::new(fmt(x.kind, v)).color(color));
    };
    let id = |r: usize| egui::Id::unique(&rows[r].id);
    columns::Table::new(&key, &cols).header_height(22.0).row_height(30.0).no_vscroll().selectable(&id).show(
        ui,
        sort,
        p,
        rows.len(),
        cell,
        |_, _| {},
    );
}
