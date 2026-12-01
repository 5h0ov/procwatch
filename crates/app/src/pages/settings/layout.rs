//! The Settings page's building blocks: group headings, the two-column grid and its rows.
use crate::theme::Palette;
use egui::{RichText, Sense, Ui, Vec2};

/// A group heading: larger and bold, with a rule, so it reads apart from the row names below it.
pub(super) fn section(ui: &mut Ui, title: &str, p: Palette) {
    ui.add_space(22.0);
    ui.label(RichText::new(title).size(17.0).strong().color(p.text));
    ui.add_space(4.0);
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, p.border);
    ui.add_space(10.0);
}

/// A setting's name (left column): regular weight and muted, below the group heading.
pub(super) fn name(ui: &mut Ui, text: &str, p: Palette) {
    // At the top of its row, beside the setting's first line, not centred on a tall row.
    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.label(RichText::new(text).size(13.5).color(p.muted));
    });
}

pub(super) fn grid(ui: &mut Ui, id: &str, body: impl FnOnce(&mut Ui)) {
    egui::Grid::new(id).num_columns(2).min_col_width(150.0).spacing([24.0, 12.0]).show(ui, body);
}

/// One grid row: the setting's name, then its controls stacked top to bottom (control, hint).
pub(super) fn row(ui: &mut Ui, label: &str, p: Palette, body: impl FnOnce(&mut Ui)) {
    name(ui, label, p);
    ui.vertical(body);
    ui.end_row();
}
