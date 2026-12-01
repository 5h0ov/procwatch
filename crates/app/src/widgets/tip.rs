//! Tooltips above the item (egui's default is below). Falls back to below or the sides only when
//! there's no room above.
use egui::{RectAlign, Response};

const PLACES: [RectAlign; 3] = [RectAlign::BOTTOM, RectAlign::RIGHT, RectAlign::LEFT];

pub fn tip(r: Response, text: &str) -> Response {
    let mut t = egui::Tooltip::for_enabled(&r);
    t.popup = t.popup.align(RectAlign::TOP).align_alternatives(&PLACES);
    t.show(|ui| ui.label(text));
    r
}

/// `tip` with a built-up tooltip (see `Rich`), placed the same way.
pub fn tip_ui(r: Response, add: impl FnOnce(&mut egui::Ui)) -> Response {
    let mut t = egui::Tooltip::for_enabled(&r);
    t.popup = t.popup.align(RectAlign::TOP).align_alternatives(&PLACES);
    t.show(add);
    r
}

/// A tooltip with structure, for when one line isn't enough: a title, a muted line under it, an
/// accented callout for the one thing that matters most, then bullets or sections. Plain tooltips
/// stay plain (`tip`); use this only when there are several pieces to read.
pub struct Rich<'a> {
    ui: &'a mut egui::Ui,
    p: crate::theme::Palette,
}

impl<'a> Rich<'a> {
    pub fn new(ui: &'a mut egui::Ui, p: crate::theme::Palette) -> Self {
        ui.set_max_width(420.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        Self { ui, p }
    }

    pub fn title(self, t: &str) -> Self {
        self.ui.label(egui::RichText::new(t).strong().size(13.5).color(self.p.text));
        self
    }

    /// Muted line under the title (a score, a PID).
    pub fn sub(self, t: &str) -> Self {
        self.ui.label(egui::RichText::new(t).size(12.0).color(self.p.muted));
        self
    }

    /// The main point, set off by an accent bar on its left.
    pub fn callout(self, t: &str) -> Self {
        self.ui.add_space(4.0);
        let p = self.p;
        let r = self.ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.add(egui::Label::new(egui::RichText::new(t).strong().color(p.text)).wrap());
        });
        let rect = r.response.rect;
        self.ui.painter().vline(
            rect.left() + 2.0,
            rect.y_range(),
            egui::Stroke::new(2.0, p.accent.gamma_multiply(0.7)),
        );
        self.ui.add_space(2.0);
        self
    }

    /// Small muted heading before a group of lines.
    pub fn heading(self, t: &str) -> Self {
        self.ui.add_space(6.0);
        self.ui.label(egui::RichText::new(t).size(11.5).color(self.p.muted));
        self
    }

    /// One point, with a dot, wrapping under its own text.
    pub fn bullet(self, t: &str) -> Self {
        let p = self.p;
        self.ui.horizontal_top(|ui| {
            let (dot, _) = ui.allocate_exact_size(egui::vec2(12.0, 16.0), egui::Sense::hover());
            ui.painter().circle_filled(egui::pos2(dot.left() + 4.0, dot.center().y), 2.0, p.muted);
            ui.add(egui::Label::new(egui::RichText::new(t).color(p.text)).wrap());
        });
        self
    }

    /// Code-like text (paths, arguments): fixed width, wraps anywhere.
    pub fn mono(self, t: &str) -> Self {
        self.ui.add(egui::Label::new(egui::RichText::new(t).monospace().size(12.0).color(self.p.text)).wrap());
        self
    }

    pub fn ui(&mut self) -> &mut egui::Ui {
        self.ui
    }
}
