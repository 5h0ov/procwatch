//! Shared text pieces every page draws the same way: title, busy row, hint line, empty state.

use crate::theme::Palette;
use egui::{RichText, Ui};

/// The page title at the top of each page.
pub fn title(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(RichText::new(text).size(20.0).color(p.text));
}

/// A page's title with what the page does under it, before any controls (so the description
/// reads as the page's, not as the first control's).
pub fn page_header(ui: &mut Ui, text: &str, about: &str, p: Palette) {
    title(ui, text, p);
    ui.add_space(2.0);
    hint(ui, about, p);
}

/// A spinner with a muted label beside it, for lists still being read. Draws its own horizontal
/// row, so call it from a vertical layout (not from inside another row).
pub fn busy(ui: &mut Ui, text: &str, p: Palette) {
    ui.horizontal(|ui| {
        ui.spinner();
        ui.label(RichText::new(text).color(p.muted));
    });
}

/// A small muted status or hint line ("12 services, 5 running"). A plain label, so it wraps in
/// vertical layouts and stays on one line inside a row.
pub fn hint(ui: &mut Ui, text: impl Into<String>, p: Palette) {
    ui.label(RichText::new(text).size(12.0).color(p.muted));
}

/// A muted line standing in for a list or chart with nothing in it.
pub fn empty(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(RichText::new(text).color(p.muted));
}

/// The line a page shows when this OS has no reader for its list (`what` is plural: "Services").
pub fn unsupported(ui: &mut Ui, what: &str, p: Palette) {
    empty(ui, &format!("{what} aren't supported on this system yet."), p);
}
