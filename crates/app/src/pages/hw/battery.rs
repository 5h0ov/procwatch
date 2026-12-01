use super::{facts, series, HwPane};
use crate::format;
use crate::theme::Palette;
use egui::Ui;
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;

pub fn header(snap: &Snapshot) -> (String, String) {
    let b = snap.hardware.battery.as_ref();
    let ups = b.is_some_and(|b| b.ups);
    let state = match b.map(|b| (b.charging, b.rate_w)) {
        Some((Some(true), _)) => "Charging",
        Some((_, Some(r))) if r < 0.0 && ups => "Power cut: running on the UPS",
        Some((_, Some(r))) if r < 0.0 => "On battery",
        Some(_) if ups => "On mains power",
        Some(_) => "Plugged in",
        None => "",
    };
    (if ups { "UPS" } else { "Battery" }.into(), state.into())
}

pub fn pane(ui: &mut Ui, pane: HwPane, snap: &Snapshot, h: &SystemHistory, p: Palette) {
    let Some(b) = &snap.hardware.battery else { return };
    // No rate at all means no current is flowing: on the charger and full (or holding a charge
    // limit). Said in words, not a dash, so it doesn't look like a missing reading.
    let idle = b.rate_w.is_none() && b.charging != Some(true);
    let full = b.percent.is_some_and(|p| p >= 99.5);
    let resting = match (idle, full) {
        (true, true) => "Fully charged",
        (true, false) => "Not charging",
        _ => "",
    };
    let rate = b
        .rate_w
        .map_or_else(|| if resting.is_empty() { format::DASH.into() } else { "0 W".into() }, |r| format!("{r:+.1} W"));
    match pane {
        HwPane::Facts => {
            let left = b.minutes_left.map_or_else(
                || if resting.is_empty() { format::DASH.into() } else { format!("{resting}, on the charger") },
                |m| format!("{} h {:02} min", m / 60, m % 60),
            );
            // As battery tools show it: health is full charge vs. design, wear is what's lost.
            let health = match (b.full_wh, b.design_wh) {
                (Some(f), Some(d)) if d > 0.0 => {
                    let h = (f / d * 100.0).min(100.0);
                    format!("{h:.1}% ({:.1}% wear)", 100.0 - h)
                }
                _ => format::DASH.into(),
            };
            let mwh = |wh: Option<f32>| {
                wh.map_or(format::DASH.into(), |w| format!("{} mWh", format::thousands((w * 1000.0).round() as u64)))
            };
            let now = b.full_wh.zip(b.percent).map(|(f, pc)| f * pc / 100.0);
            facts(
                ui,
                "battery-facts",
                &[
                    ("Charge", format::percent(b.percent)),
                    ("Rate", rate),
                    ("Time left", left),
                    ("Current capacity", mwh(now)),
                    ("Full charge capacity", mwh(b.full_wh)),
                    ("Design capacity", mwh(b.design_wh)),
                    ("Health", health),
                ],
                p,
            );
        }
        HwPane::BatteryRate => {
            let empty = match resting {
                "Fully charged" => "Fully charged: no current in or out",
                "Not charging" => "Not charging or discharging right now",
                _ => "No data",
            };
            super::fill_chart_or(
                ui,
                &rate,
                series(h, "battery/rate"),
                None,
                crate::widgets::chart::fmt::watts,
                empty,
                p,
            )
        }
        _ => {}
    }
}
