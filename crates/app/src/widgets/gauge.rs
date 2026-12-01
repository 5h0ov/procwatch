//! A speedometer-style dial: a 240° track, the value as a coloured arc, the number in the middle
//! and the scale's ends under it. Used for fans, where the speed matters more than its history.
use crate::theme::Palette;
use egui::{Color32, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use std::f32::consts::PI;

/// The dial's sweep: from lower left (150°, y points down), clockwise over the top, to lower
/// right (30°).
const START: f32 = PI * 5.0 / 6.0;
const SWEEP: f32 = PI * 4.0 / 3.0;

/// Draws a dial in `rect` for `value` on a `0..=max` scale. `text` is the big number,
/// `unit` the small word under it, `label` what it is (under the dial).
#[allow(clippy::too_many_arguments)]
pub fn dial(ui: &Ui, rect: Rect, value: f32, max: f32, text: &str, unit: &str, label: &str, p: Palette) {
    let painter = ui.painter_at(rect);
    // Height budget, top to bottom: margin, the arc (r above the centre, r/2 down to its feet),
    // the stroke, the scale labels under the feet, then the name.
    const TOP: f32 = 6.0;
    const SCALE_H: f32 = 16.0;
    let label_h = if label.is_empty() { 0.0 } else { 20.0 };
    let room = rect.height() - TOP - SCALE_H - label_h - 12.0;
    let r = (rect.width() / 2.0 - 12.0).min(room / 1.5);
    if r < 20.0 {
        return;
    }
    let w = (r * 0.13).clamp(5.0, 11.0);
    let c = Pos2::new(rect.center().x, rect.top() + TOP + w / 2.0 + r);
    let frac = if max > 0.0 { (value / max).clamp(0.0, 1.0) } else { 0.0 };
    painter.add(arc(c, r, START, START + SWEEP, Stroke::new(w, p.border)));
    if frac > 0.0 {
        painter.add(arc(c, r, START, START + SWEEP * frac, Stroke::new(w, level_color(frac, p))));
    }
    // Tick marks at quarters, inside the track; a small dial has no room for them under the value.
    let ticks = r >= 44.0;
    if ticks {
        for i in 0..=4 {
            let a = START + SWEEP * i as f32 / 4.0;
            let dir = Vec2::angled(a);
            painter.line_segment(
                [c + dir * (r - w - 3.0), c + dir * (r - w - 8.0)],
                Stroke::new(1.0, p.muted.gamma_multiply(0.6)),
            );
        }
    }
    // The value is sized to fit inside the ring (a long one like "4,600" in a small dial ran over
    // the ticks and the unit), then the unit sits right under it, never on top.
    let inner = 2.0 * (r - w - if ticks { 10.0 } else { 4.0 });
    let mut size = (r * 0.38).clamp(12.0, 30.0);
    let mut galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), p.text);
    if galley.size().x > inner {
        size = (size * inner / galley.size().x).max(10.0);
        galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), p.text);
    }
    let unit_g = painter.layout_no_wrap(unit.to_owned(), egui::FontId::proportional(11.0), p.muted);
    let block = galley.size().y + unit_g.size().y;
    let top = c.y - block / 2.0;
    painter.galley(egui::pos2(c.x - galley.size().x / 2.0, top), galley.clone(), p.text);
    painter.galley(egui::pos2(c.x - unit_g.size().x / 2.0, top + galley.size().y), unit_g, p.muted);
    // Scale ends under the dial's two feet, then the name under the whole dial.
    let foot = |a: f32| c + Vec2::angled(a) * r + Vec2::new(0.0, w / 2.0 + 4.0);
    let small = egui::FontId::proportional(10.5);
    painter.text(foot(START), egui::Align2::CENTER_TOP, "0", small.clone(), p.muted);
    painter.text(foot(START + SWEEP), egui::Align2::CENTER_TOP, short(max), small, p.muted);
    if !label.is_empty() {
        let y = foot(START).y + SCALE_H + 2.0;
        painter.text(Pos2::new(c.x, y), egui::Align2::CENTER_TOP, label, egui::FontId::proportional(13.0), p.text);
    }
}

/// A typical laptop fan's top speed, until the hardware or this fan's history says otherwise.
/// (Fans report their speed, not their maximum, so a % would be a guess.)
const FAN_SCALE_RPM: f32 = 6000.0;

/// The fastest each fan has run, by sensor id (saved in settings as `fan_tops`).
static TOPS: std::sync::Mutex<std::collections::BTreeMap<String, f32>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Below this, a fan hasn't been seen anywhere near full speed yet, so its fastest so far would
/// make a quiet fan look flat out.
const LEARNED_MIN_RPM: f32 = 4500.0;

pub fn load_fan_tops(t: &std::collections::BTreeMap<String, f32>) {
    *TOPS.lock().unwrap() = t.clone();
}

pub fn fan_tops() -> std::collections::BTreeMap<String, f32> {
    TOPS.lock().unwrap().clone()
}

/// A fan's dial in RPM. The scale is, in order of trust: the top the hardware reports (`max`),
/// the fastest this fan has run once that's near full speed, or a typical 6,000 RPM.
/// `note` (from the reader, see `Sensor::note`) shows when hovering the dial.
#[allow(clippy::too_many_arguments)]
pub fn fan_dial(
    ui: &Ui,
    rect: Rect,
    id: &str,
    rpm: f32,
    max: Option<f32>,
    note: Option<&str>,
    label: &str,
    p: Palette,
) {
    let learned = {
        let mut t = TOPS.lock().unwrap();
        let top = t.entry(id.to_string()).or_insert(0.0);
        *top = top.max(rpm);
        *top
    };
    let scale = match max {
        Some(m) => m.max(rpm),
        None if learned >= LEARNED_MIN_RPM => learned,
        None => FAN_SCALE_RPM,
    };
    // Rounded up to a hundred so the end label reads cleanly ("5.5k").
    let scale = (scale / 100.0).ceil() * 100.0;
    dial(ui, rect, rpm, scale, &crate::format::thousands(rpm.round() as u64), "RPM", label, p);
    // What the number is, when the reader says (some firmware reports a set speed in steps, so a
    // steady value isn't frozen); a real RPM count needs no explaining.
    if let Some(note) = note {
        let r = ui.interact(rect, ui.scope_id().with(("fan-dial", id)), egui::Sense::hover());
        crate::widgets::tip::tip(r, note);
    }
}

/// Accent while calm, orange near the top of the scale, red at it. Steps, not a blend: halfway
/// between blue and orange is a dull grey that reads as "off", not "busy".
fn level_color(frac: f32, p: Palette) -> Color32 {
    match frac {
        f if f < 0.8 => p.accent,
        f if f < 0.95 => Color32::from_rgb(0xF0, 0x9A, 0x3E),
        _ => Color32::from_rgb(0xE5, 0x48, 0x4D),
    }
}

/// "6k" for scale labels.
fn short(v: f32) -> String {
    if v >= 1000.0 {
        format!("{}k", (v / 1000.0 * 10.0).round() / 10.0)
    } else {
        format!("{v:.0}")
    }
}

fn arc(c: Pos2, r: f32, from: f32, to: f32, s: Stroke) -> Shape {
    let n = (((to - from).abs() / SWEEP) * 64.0).ceil().max(2.0) as usize;
    Shape::line((0..=n).map(|i| c + Vec2::angled(from + (to - from) * i as f32 / n as f32) * r).collect(), s)
}
