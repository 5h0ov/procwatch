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

/// The turning circle for work under way, in the theme's accent (egui's own is the text colour).
pub fn spinner(ui: &mut Ui, p: Palette) {
    ui.add(egui::Spinner::new().color(p.accent));
}

/// A spinner with a muted label beside it, for lists still being read. Draws its own horizontal
/// row, so call it from a vertical layout (not from inside another row).
pub fn busy(ui: &mut Ui, text: &str, p: Palette) {
    ui.horizontal(|ui| {
        spinner(ui, p);
        ui.label(RichText::new(text).color(p.muted));
    });
}

/// A small muted status or hint line ("12 services, 5 running"). A plain label, so it wraps in
/// vertical layouts and stays on one line inside a row.
pub fn hint(ui: &mut Ui, text: impl Into<String>, p: Palette) {
    ui.label(RichText::new(text).size(12.0).color(p.muted));
}

/// One point of a list, with a dot, wrapping under its own text.
pub fn bullet(ui: &mut Ui, text: &str, p: Palette) {
    ui.horizontal_top(|ui| {
        // As tall as a line, so the dot is centred on the first one.
        let line = ui.text_style_height(&egui::TextStyle::Body);
        let (dot, _) = ui.allocate_exact_size(egui::vec2(12.0, line), egui::Sense::hover());
        ui.painter().circle_filled(egui::pos2(dot.left() + 4.0, dot.center().y), 2.0, p.muted);
        ui.add(egui::Label::new(RichText::new(text).color(p.text)).wrap());
    });
}

/// `hint` with the first of `texts` (longest first) that fits what's left of the row; none if even
/// the last doesn't, rather than drawing over the controls beside it.
pub fn hint_that_fits(ui: &mut Ui, texts: Vec<String>, p: Palette) {
    let room = ui.available_width();
    let font = egui::FontId::proportional(12.0);
    let width = |t: &String| ui.painter().layout_no_wrap(t.clone(), font.clone(), p.muted).size().x;
    if let Some(t) = texts.into_iter().find(|t| width(t) <= room) {
        hint(ui, t, p);
    }
}

/// A muted line standing in for a list or chart with nothing in it.
pub fn empty(ui: &mut Ui, text: &str, p: Palette) {
    ui.label(RichText::new(text).color(p.muted));
}

/// The line a page shows when this OS has no reader for its list (`what` is plural: "Services").
pub fn unsupported(ui: &mut Ui, what: &str, p: Palette) {
    empty(ui, &format!("{what} aren't supported on this system yet."), p);
}
