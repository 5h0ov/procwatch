//! Small metric card: title, current value, and a chart of the last minutes.
use crate::format;
use crate::theme::Palette;
use egui::{Color32, Pos2, Sense, Shape, Stroke, Ui};
use procwatch_core::hardware::{GpuKind, Sensor, SensorKind};
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;
use serde::{Deserialize, Serialize};

/// Cards available for the overview. Append only, so saved layouts keep loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardKind {
    Cpu,
    Memory,
    Power,
    CpuTemp,
    /// Task Manager's GPU number.
    Gpu(u32),
}

impl CardKind {
    pub fn title(self) -> &'static str {
        match self {
            CardKind::Cpu => "CPU",
            CardKind::Memory => "Memory",
            CardKind::Power => "Power",
            CardKind::CpuTemp => "CPU temperature",
            CardKind::Gpu(_) => "GPU",
        }
    }
}

/// The first temperature that isn't the CPU's own, for machines where that one can't be read. (The
/// list also holds fan speeds.)
fn other_temperature(snap: &Snapshot) -> Option<&Sensor> {
    snap.hardware.sensors.iter().find(|s| s.kind == SensorKind::TemperatureC && s.value.is_some())
}

/// Cards this machine can show: the basics, CPU temperature if any temperature reads, and one per GPU.
pub fn available_cards(snap: &Snapshot) -> Vec<CardKind> {
    let mut v = vec![CardKind::Cpu, CardKind::Memory, CardKind::Power];
    let hw = &snap.hardware;
    if hw.cpu.package_temp_c.is_some() || other_temperature(snap).is_some() {
        v.push(CardKind::CpuTemp);
    }
    v.extend(hw.gpus.iter().filter(|g| g.kind != GpuKind::Npu).map(|g| CardKind::Gpu(g.index)));
    v
}

fn device_series(hist: &SystemHistory, name: &str) -> Vec<f32> {
    hist.devices.get(name).map(|h| h.iter().map(|v| v.unwrap_or(0.0)).collect()).unwrap_or_default()
}

/// Draws the card. Returns true if the card is being dragged (to move the card).
pub fn show(ui: &mut Ui, kind: CardKind, snap: &Snapshot, hist: &SystemHistory, p: Palette) -> bool {
    let rect = ui.max_rect();
    crate::theme::panel(ui.painter(), rect, p);
    let inner = rect.shrink(12.0);
    let ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));

    // The whole card is a handle; the movement threshold keeps clicks from dragging.
    let title_rect = rect;
    let drag = ui.interact(title_rect, ui.scope_id().with("card-drag"), Sense::drag());

    let (value, sub, series, max): (String, String, Vec<f32>, f32) = match kind {
        CardKind::Cpu => (
            format::percent(Some(snap.system.cpu_busy_percent)),
            format!("{} logical processors", snap.system.logical_cpus),
            hist.cpu.iter().collect(),
            100.0,
        ),
        CardKind::Memory => {
            let s = &snap.system;
            let pct = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 * 100.0 } else { 0.0 };
            (
                format!("{} / {}", format::gigabytes(s.mem_used), format::gigabytes(s.mem_total)),
                format!("{pct:.0}% in use"),
                hist.mem_used.iter().map(|v| v as f32).collect(),
                s.mem_total.max(1) as f32,
            )
        }
        CardKind::Power => {
            let series: Vec<f32> = hist.package_w.iter().map(|v| v.unwrap_or(0.0)).collect();
            let max = series.iter().copied().fold(15.0f32, f32::max) * 1.15;
            match snap.power.package_w {
                // The chip's own sensor, so no qualifier: only estimates are labelled ("Est.").
                Some(w) => (format::watts(Some(w)), "CPU package".into(), series, max),
                None => (format::DASH.into(), "No power sensor on this machine".into(), Vec::new(), 1.0),
            }
        }
        CardKind::CpuTemp => {
            let t = snap.hardware.cpu.package_temp_c;
            let (sub, name) = if t.is_some() {
                ("CPU package".to_string(), "cpu/temp".to_string())
            } else {
                // No package sensor: fall back to the first ACPI zone, titled and labelled as such.
                match other_temperature(snap) {
                    Some(s) => (s.label.clone(), format!("sensor:{}", s.id)),
                    None if !snap.hardware.ready => ("Reading…".into(), String::new()),
                    None => ("No temperature sensor readable".into(), String::new()),
                }
            };
            let value = t.or_else(|| other_temperature(snap).and_then(|s| s.value));
            (format::celsius(value), sub, device_series(hist, &name), 105.0)
        }
        CardKind::Gpu(i) => match snap.hardware.gpus.iter().find(|g| g.index == i && g.kind != GpuKind::Npu) {
            Some(g) => {
                let mut sub = g.name.clone();
                if g.powered_off {
                    sub = format!("{sub} · off");
                } else if let Some(t) = g.temp_c {
                    sub = format!("{sub} · {}", format::celsius(Some(t)));
                }
                (format::percent(g.busy_percent), sub, device_series(hist, &format!("gpu:{}/busy", g.id)), 100.0)
            }
            None if !snap.hardware.ready => (format::DASH.into(), "Reading…".into(), Vec::new(), 100.0),
            None => (format::DASH.into(), "Not present".into(), Vec::new(), 100.0),
        },
    };
    let title = match kind {
        CardKind::Gpu(i) => format!("GPU {i}"),
        // Firmware's own sensor, often on the board and far cooler than the CPU: not to be read as it.
        CardKind::CpuTemp if snap.hardware.cpu.package_temp_c.is_none() && other_temperature(snap).is_some() => {
            "System temperature".into()
        }
        k => k.title().to_string(),
    };

    // Text on top, chart in the space below it. Only when the card is too short for that does the
    // chart sit faintly behind the text. Text that doesn't fit the width is shortened with "…".
    let painter = ui.painter_at(inner);
    let w = inner.width();
    let line = |text: String, size: f32, color: Color32, rows: usize| {
        let mut job = egui::text::LayoutJob::single_section(
            text,
            egui::TextFormat::simple(egui::FontId::proportional(size), color),
        );
        job.wrap = egui::text::TextWrapping {
            max_width: w,
            max_rows: rows,
            break_anywhere: false,
            overflow_character: Some('…'),
        };
        painter.layout_job(job)
    };
    let big = if w < 150.0 || inner.height() < 90.0 { 17.0 } else { 22.0 };
    let title = line(title, 12.0, p.muted, 1);
    let value = line(value, big, p.text, 1);
    // The subtitle may wrap onto a second line and overlap the top of the chart; the chart only
    // needs to stay clear of the title and value.
    let sub = line(sub, 11.5, p.muted, 2);
    // Wide card: chart to the right of the text, full height. Once squeezing makes them meet, the
    // chart moves under the whole text block. Too small for either: no chart, just the numbers.
    let th = title.size().y;
    let vh = value.size().y;
    let block_w = title.size().x.max(value.size().x).max(sub.size().x);
    let block_h = th + 2.0 + vh + 1.0 + sub.size().y;
    let beside = egui::Rect::from_min_max(egui::pos2(inner.left() + block_w + 16.0, inner.top()), inner.max);
    let below = egui::Rect::from_min_max(egui::pos2(inner.left(), inner.top() + block_h + 8.0), inner.max);
    let unit = match kind {
        CardKind::Cpu | CardKind::Gpu(_) => crate::widgets::chart::fmt::percent,
        CardKind::Memory => crate::widgets::chart::fmt::gigabytes,
        CardKind::Power => crate::widgets::chart::fmt::watts,
        CardKind::CpuTemp => crate::widgets::chart::fmt::celsius,
    };
    let chart_rect = if beside.width() >= 120.0 && beside.height() >= 24.0 {
        Some(beside)
    } else {
        (below.height() >= 24.0).then_some(below)
    };
    if let Some(r) = chart_rect {
        sparkline(&ui, r, &series, max, p.accent, p.border, 1.0);
        // Hover for the value at any point, like the full charts (no axis labels: no room).
        let vals: Vec<Option<f32>> = series.iter().map(|v| Some(*v)).collect();
        crate::widgets::chart::hover(&ui, r, &vals, max, p.accent, 60, p, crate::widgets::chart::Opts::new(unit));
    }

    let mut y = inner.top();
    painter.galley(egui::pos2(inner.left(), y), title, p.muted);
    y += th + 2.0;
    painter.galley(egui::pos2(inner.left(), y), value, p.text);
    painter.galley(egui::pos2(inner.left(), y + vh + 1.0), sub, p.muted);
    held(&ui, rect, &drag, p);
    real_drag(&ui, &drag)
}

/// A held card is marked like a drop target, so it's clear it's picked up before it moves.
/// Only after a short hold (or once it moves), so an ordinary click on a row or button inside the
/// card doesn't flash the whole card.
pub fn held(ui: &Ui, rect: egui::Rect, drag: &egui::Response, p: Palette) {
    const HOLD: f64 = 0.2;
    if !drag.is_pointer_button_down_on() {
        return;
    }
    let held_for = ui.input(|i| i.pointer.press_start_time().map_or(0.0, |t| i.time - t));
    if held_for < HOLD && !real_drag(ui, drag) {
        // Come back when the hold is long enough to count.
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(HOLD - held_for));
        return;
    }
    {
        ui.painter().rect(
            rect.shrink(2.0),
            crate::theme::panel_radius(),
            p.accent.gamma_multiply(0.18),
            Stroke::new(1.5, p.accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// `strength` fades the chart when it has to sit behind text.
fn sparkline(ui: &Ui, rect: egui::Rect, values: &[f32], max: f32, accent: Color32, grid: Color32, strength: f32) {
    let accent = accent.gamma_multiply(strength);
    let painter = ui.painter_at(rect);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, grid));
    if values.len() < 2 {
        return;
    }
    // Always 60 slots wide so the chart scrolls instead of stretching while history fills up.
    let slots = 60usize;
    let start = values.len().saturating_sub(slots);
    let shown = &values[start..];
    let step = rect.width() / (slots - 1) as f32;
    let x0 = rect.right() - step * (shown.len() - 1) as f32;
    let pts: Vec<Pos2> = shown
        .iter()
        .enumerate()
        .map(|(i, v)| Pos2::new(x0 + i as f32 * step, rect.bottom() - (v / max).clamp(0.0, 1.0) * rect.height()))
        .collect();
    for w in pts.windows(2) {
        // Fill as thin quads, since the area under the line isn't convex in general.
        let quad = vec![w[0], w[1], Pos2::new(w[1].x, rect.bottom()), Pos2::new(w[0].x, rect.bottom())];
        painter.add(Shape::convex_polygon(quad, accent.gamma_multiply(0.12), Stroke::NONE));
    }
    painter.add(Shape::line(pts, Stroke::new(1.5, accent)));
}

/// Pixels the pointer must move with the button held before a press counts as a drag.
const DRAG_START_PX: f32 = 4.0;

/// A press becomes a drag as soon as the pointer moves a few pixels; there is no waiting.
/// A click without movement never moves the card.
pub fn real_drag(ui: &Ui, r: &egui::Response) -> bool {
    r.is_pointer_button_down_on()
        && ui.input(|i| match (i.pointer.press_origin(), i.pointer.latest_pos()) {
            (Some(a), Some(b)) => a.distance(b) >= DRAG_START_PX,
            _ => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fans are in the same list as temperatures: on a machine with a fan sensor and no temperature,
    // the card showed the fan's 4,400 RPM as 4,400 °C.
    #[test]
    fn a_fan_speed_is_not_a_temperature() {
        let sensor = |kind, value| Sensor {
            id: "x".into(),
            label: "x".into(),
            source: "test",
            kind,
            value: Some(value),
            max: None,
            note: None,
        };
        let mut snap = Snapshot::empty();
        snap.hardware.sensors = vec![sensor(SensorKind::Rpm, 4400.0)];
        assert!(!available_cards(&snap).contains(&CardKind::CpuTemp));
        snap.hardware.sensors.push(sensor(SensorKind::TemperatureC, 28.0));
        assert_eq!(other_temperature(&snap).and_then(|s| s.value), Some(28.0));
    }
}
