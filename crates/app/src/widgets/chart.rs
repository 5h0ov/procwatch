//! Line charts: fixed time window, dotted grid with value labels, a time axis, and a hover readout
//! (crosshair, dot and "value · 12 s ago"). Cheap by design: one mesh for the area, one line, a
//! few cached labels; the hover parts are drawn only while the pointer is over the chart.
use crate::theme::Palette;
use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, Ui};
use std::sync::atomic::{AtomicU32, Ordering};

/// Seconds between history points (the refresh interval), set by the app each frame.
static SLOT_SECS: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0

pub fn set_slot_secs(secs: f32) {
    SLOT_SECS.store(secs.max(0.05).to_bits(), Ordering::Relaxed);
}

fn slot_secs() -> f32 {
    f32::from_bits(SLOT_SECS.load(Ordering::Relaxed))
}

/// How a chart labels itself.
#[derive(Clone, Copy)]
pub struct Opts {
    /// Formats a value for the y-axis labels and the hover readout.
    pub fmt: fn(f32) -> String,
    /// Points are history at the refresh interval, newest on the right: label time as "ago".
    /// `false` for charts whose x axis is something else (a recording's own timeline).
    pub ago: bool,
    /// Show the crosshair and value under the pointer.
    pub hover: bool,
    /// Bottom of the scale: 0, or below it for series that go negative (battery discharge).
    pub min: f32,
    /// What to say when there's nothing to draw.
    pub empty: &'static str,
}

impl Opts {
    pub fn new(fmt: fn(f32) -> String) -> Self {
        Self { fmt, ago: true, hover: true, min: 0.0, empty: "No data" }
    }
}

/// Draws `values` (oldest first) into `rect`, scaled to `0..=max`, with grid, labels and hover.
/// `None` breaks the line.
#[allow(clippy::too_many_arguments)]
pub fn line(
    ui: &Ui,
    rect: Rect,
    values: impl Iterator<Item = Option<f32>>,
    max: f32,
    color: Color32,
    p: Palette,
    slots: usize,
    o: Opts,
) {
    let painter = ui.painter_at(rect);
    // No frame: the card already is one, and a box inside it read as a card within a card. A
    // baseline alone anchors the zero line.
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.border));
    let vals: Vec<Option<f32>> = values.collect();
    // Nothing to show (e.g. no battery rate while plugged in): just say so, without an empty grid,
    // scale or hover readout.
    if vals[vals.len().saturating_sub(slots)..].iter().all(Option::is_none) {
        ui.painter_at(rect).text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            o.empty,
            egui::FontId::proportional(12.0),
            p.muted,
        );
        return;
    }
    grid(ui, rect, max, slots, p, o);
    trace_vals(ui, rect, &vals, o.min, max, color, slots);
    if o.hover {
        hover(ui, rect, &vals, max, color, slots, p, o);
    }
}

/// Just the line, no frame or grid: for a second series drawn over `line`.
pub fn trace(ui: &Ui, rect: Rect, values: impl Iterator<Item = Option<f32>>, max: f32, color: Color32, slots: usize) {
    let vals: Vec<Option<f32>> = values.collect();
    trace_vals(ui, rect, &vals, 0.0, max, color, slots);
}

/// Where point `i` of the last `slots` points sits, with `n` points shown (right-aligned, so a
/// history that hasn't filled up yet grows from the right instead of stretching).
fn x_of(rect: Rect, slots: usize, n: usize, i: usize) -> f32 {
    let step = rect.width() / (slots.max(2) - 1) as f32;
    rect.right() - step * (n - 1 - i) as f32
}

fn y_of(rect: Rect, v: f32, min: f32, max: f32) -> f32 {
    rect.bottom() - ((v - min) / (max - min)).clamp(0.0, 1.0) * rect.height()
}

fn trace_vals(ui: &Ui, rect: Rect, vals: &[Option<f32>], min: f32, max: f32, color: Color32, slots: usize) {
    let shown = &vals[vals.len().saturating_sub(slots)..];
    if shown.len() < 2 || max <= min {
        return;
    }
    let painter = ui.painter_at(rect);
    let fill = color.gamma_multiply(0.12);
    let mut run: Vec<Pos2> = Vec::new();
    let mut mesh = Mesh::default();
    // The area fills towards zero, so negative values hang down from it.
    let zero = y_of(rect, 0.0, min, max);
    let flush = |run: &mut Vec<Pos2>, mesh: &mut Mesh| {
        if run.len() >= 2 {
            // The area under the line as one strip of triangles (one mesh, not a shape per point).
            let base = mesh.vertices.len() as u32;
            for p in run.iter() {
                mesh.colored_vertex(*p, fill);
                mesh.colored_vertex(Pos2::new(p.x, zero), fill);
            }
            for k in 0..run.len() as u32 - 1 {
                let (a, b) = (base + 2 * k, base + 2 * k + 2);
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(b, a + 1, b + 1);
            }
            painter.add(Shape::line(std::mem::take(run), Stroke::new(1.5, color)));
        }
        run.clear();
    };
    for (i, v) in shown.iter().enumerate() {
        match v {
            Some(v) => run.push(Pos2::new(x_of(rect, slots, shown.len(), i), y_of(rect, *v, min, max))),
            None => flush(&mut run, &mut mesh),
        }
    }
    flush(&mut run, &mut mesh);
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

/// Dotted grid at quarters, value labels down the left, and the time span along the bottom.
/// Small charts keep only the top label so the numbers never crowd the line.
fn grid(ui: &Ui, rect: Rect, max: f32, slots: usize, p: Palette, o: Opts) {
    let painter = ui.painter_at(rect);
    let dots = Stroke::new(1.0, p.border.gamma_multiply(0.8));
    let font = egui::FontId::proportional(10.0);
    let label = p.muted.gamma_multiply(0.85);
    // Room for a label at every grid line without them touching (they're ~12 px tall).
    let tall = rect.height() >= 160.0;
    for i in 1..4 {
        let y = rect.top() + rect.height() * i as f32 / 4.0;
        painter.extend(Shape::dashed_line(&[Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], dots, 2.0, 3.0));
        if tall {
            let v = max - (max - o.min) * i as f32 / 4.0;
            painter.text(
                Pos2::new(rect.left() + 5.0, y - 1.0),
                egui::Align2::LEFT_BOTTOM,
                (o.fmt)(v),
                font.clone(),
                label,
            );
        }
    }
    // A scale that crosses zero gets a solid line there, so charge and discharge read apart.
    if o.min < 0.0 && max > 0.0 {
        let y = y_of(rect, 0.0, o.min, max);
        painter.hline(rect.x_range(), y, Stroke::new(1.0, p.muted.gamma_multiply(0.6)));
        painter.text(
            Pos2::new(rect.left() + 5.0, y - 1.0),
            egui::Align2::LEFT_BOTTOM,
            (o.fmt)(0.0),
            font.clone(),
            label,
        );
    }
    if rect.height() >= 50.0 && max > o.min {
        painter.text(rect.left_top() + egui::vec2(5.0, 3.0), egui::Align2::LEFT_TOP, (o.fmt)(max), font.clone(), label);
    }
    if o.ago && tall && rect.width() >= 160.0 {
        let span = slots.max(2) as f32 * slot_secs();
        let b = rect.bottom() - 3.0;
        painter.text(Pos2::new(rect.left() + 5.0, b), egui::Align2::LEFT_BOTTOM, ago(span), font.clone(), label);
        painter.text(Pos2::new(rect.right() - 5.0, b), egui::Align2::RIGHT_BOTTOM, "now", font, label);
    }
}

/// Under the pointer: a vertical line at the nearest point, a dot on the line and its value.
/// Also used by the Overview cards' sparklines, which lay points out the same way.
#[allow(clippy::too_many_arguments)]
pub fn hover(ui: &Ui, rect: Rect, vals: &[Option<f32>], max: f32, color: Color32, slots: usize, p: Palette, o: Opts) {
    let Some(pos) = ui.ctx().pointer_hover_pos() else { return };
    // Not under a dialog or menu that covers the chart.
    if !ui.rect_contains_pointer(rect) {
        return;
    }
    let shown = &vals[vals.len().saturating_sub(slots)..];
    if shown.is_empty() {
        return;
    }
    // Nearest point to the pointer, among those drawn.
    let step = rect.width() / (slots.max(2) - 1) as f32;
    let from_right = ((rect.right() - pos.x) / step).round() as usize;
    if from_right >= shown.len() {
        return;
    }
    let i = shown.len() - 1 - from_right;
    let x = x_of(rect, slots, shown.len(), i);
    let painter = ui.painter_at(rect);
    painter.vline(x, rect.y_range(), Stroke::new(1.0, p.text.gamma_multiply(0.35)));
    let text = match shown[i] {
        Some(v) => {
            painter.circle(Pos2::new(x, y_of(rect, v, o.min, max)), 3.0, color, Stroke::new(1.5, p.card));
            (o.fmt)(v)
        }
        None => "no data".into(),
    };
    let when = if o.ago { ago(from_right as f32 * slot_secs()) } else { String::new() };
    // The readout floats above everything (tooltip layer) so the chart's clip doesn't cut it.
    let layer = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("chart-hover")));
    let value = layer.layout_no_wrap(text, egui::FontId::proportional(12.5), p.text);
    let time = layer.layout_no_wrap(when, egui::FontId::proportional(11.0), p.muted);
    let pad = egui::vec2(8.0, 5.0);
    let size = egui::vec2(value.size().x.max(time.size().x), value.size().y + time.size().y) + pad * 2.0;
    // Beside the crosshair, flipped to the left near the right edge so it stays inside the window.
    let mut at = Pos2::new(x + 10.0, (pos.y - size.y - 6.0).max(rect.top()));
    if at.x + size.x > ui.ctx().content_rect().right() - 4.0 {
        at.x = x - 10.0 - size.x;
    }
    let bg = Rect::from_min_size(at, size);
    layer.rect(bg, 5.0, p.popup, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    let v_h = value.size().y;
    layer.galley(bg.min + pad, value, p.text);
    layer.galley(bg.min + pad + egui::vec2(0.0, v_h), time, p.muted);
}

/// "now", "12 s ago", "3 min ago".
fn ago(secs: f32) -> String {
    match secs {
        s if s < 0.5 => "now".into(),
        s if s < 90.0 => format!("{s:.0} s ago"),
        s => format!("{:.0} min ago", s / 60.0),
    }
}

/// Highest value seen, for charts without a fixed scale (rates, watts). Never below `floor`.
pub fn auto_max(values: impl Iterator<Item = Option<f32>>, floor: f32) -> f32 {
    values.flatten().fold(floor, f32::max) * 1.1
}

/// Formatters for `Opts`, one per kind of series.
pub mod fmt {
    use crate::format;

    /// Whole numbers without ".0" (axis ticks like 25%, 100%), otherwise one decimal.
    pub fn percent(v: f32) -> String {
        if (v - v.round()).abs() < 0.05 {
            format!("{v:.0}%")
        } else {
            format::percent(Some(v))
        }
    }
    /// Series stored as bytes.
    pub fn gigabytes(v: f32) -> String {
        format::gigabytes(v.max(0.0) as u64)
    }
    /// Series stored as bytes per second.
    pub fn rate(v: f32) -> String {
        format::rate(Some(v as f64))
    }
    /// Series stored as bytes per second, shown as bits (network).
    pub fn bits(v: f32) -> String {
        format::bits(Some(v as f64))
    }
    pub fn celsius(v: f32) -> String {
        format::celsius(Some(v))
    }
    pub fn watts(v: f32) -> String {
        format::watts(Some(v))
    }
    pub fn mhz(v: f32) -> String {
        format::mhz(Some(v.max(0.0) as u32))
    }
    pub fn rpm(v: f32) -> String {
        format!("{} RPM", format::thousands(v.max(0.0).round() as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Charts read the pointer's position directly, so their value popped up over dialogs that
    // covered them. Also catches the opposite: a check so strict the value never shows.
    #[test]
    fn hover_value_stays_under_dialogs() {
        let popup = |dialog: bool| {
            let ctx = egui::Context::default();
            let p = crate::theme::default_palette(true, [255, 200, 0]);
            let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0));
            let mut shown = false;
            // egui knows what covers what from the frame before.
            for _ in 0..3 {
                let input = egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(screen.center())],
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let vals = [Some(1.0); 60];
                    hover(ui, screen.shrink(50.0), &vals, 2.0, Color32::WHITE, 60, p, Opts::new(|_| "value".into()));
                    if dialog {
                        egui::Modal::new(egui::Id::unique("dialog")).show(ui.ctx(), |ui| ui.label("dialog"));
                    }
                });
                // Nothing draws the frame here, and egui panics if its textures are dropped unused.
                out.textures_delta.clear();
                shown =
                    out.shapes.drain(..).any(|s| matches!(s.shape, egui::Shape::Text(t) if t.galley.text() == "value"));
            }
            shown
        };
        assert!(popup(false), "nothing covers the chart");
        assert!(!popup(true), "a dialog covers it");
    }
}
