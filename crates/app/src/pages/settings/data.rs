//! Settings → Units, and Refresh and history: how numbers are shown and how often they're read.
use super::layout::{grid, name, row, section};
use crate::theme::Palette;
use crate::widgets::controls::segmented;
use crate::widgets::text::hint;
use egui::Ui;
use procwatch_core::settings::{Settings, REFRESH_CHOICES_MS};

pub(super) fn units(ui: &mut Ui, s: &mut Settings, p: Palette) {
    section(ui, "Units", p);
    grid(ui, "units", |ui| {
        name(ui, "Memory", p);
        ui.horizontal(|ui| {
            segmented(ui, &mut s.units.binary_names, [(false, "MB, GB"), (true, "MiB, GiB")]);
        });
        ui.end_row();
        name(ui, "Temperature", p);
        ui.horizontal(|ui| {
            segmented(ui, &mut s.units.fahrenheit, [(false, "°C"), (true, "°F")]);
        });
        ui.end_row();
        name(ui, "Network", p);
        ui.horizontal(|ui| {
            segmented(ui, &mut s.units.network_bytes, [(false, "Bits (Kbps, Mbps)"), (true, "Bytes (KB/s, MB/s)")]);
        });
        ui.end_row();
    });
}

pub(super) fn refresh_and_history(ui: &mut Ui, s: &mut Settings, p: Palette) {
    section(ui, "Refresh and history", p);
    grid(ui, "data", |ui| {
        row(ui, "Refresh every", p, |ui| {
            ui.horizontal(|ui| {
                let choices = REFRESH_CHOICES_MS.map(|ms| (ms, format!("{} s", ms as f32 / 1000.0)));
                segmented(ui, &mut s.refresh_ms, choices);
            });
            hint(ui, "Slower refresh uses less power.", p);
        });
        row(ui, "Keep app history", p, |ui| {
            ui.horizontal(|ui| {
                let mut choices: Vec<(u32, String)> = [7u32, 30, 90].map(|d| (d, format!("{d} days"))).into();
                choices.push((0, "Forever".into()));
                segmented(ui, &mut s.history_days, choices);
            });
            hint(
                ui,
                "Older days are deleted (about 20 KB a day). A change takes effect the next time procwatch starts.",
                p,
            );
        });
    });
}
