//! Small shared controls: a segmented choice row and icon buttons with one hover look.

use crate::theme::Palette;
use egui::{Color32, Rect, Response, Ui};

/// A row of choices for one value ("MB, GB" / "MiB, GiB"), drawn into the current layout, so
/// wrap it in `ui.horizontal` if the caller isn't already in one. Returns true when it changed.
pub fn segmented<T, L>(ui: &mut Ui, value: &mut T, options: impl IntoIterator<Item = (T, L)>) -> bool
where
    T: PartialEq + Copy,
    L: Into<egui::WidgetText>,
{
    let mut changed = false;
    for (v, label) in options {
        let label: egui::WidgetText = label.into();
        let name = label.text().to_owned();
        let selected = *value == v;
        let galley = label.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button);
        let pad = ui.spacing().button_padding;
        let (rect, mut r) = ui.allocate_exact_size(galley.size() + 2.0 * pad, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let vis = ui.style().interact_selectable(&r, selected);
            if selected || r.hovered() {
                ui.painter().rect_filled(rect, vis.corner_radius, vis.weak_bg_fill);
            }
            // Centred on the capitals (cap top to baseline), not the line box: the box keeps room
            // below the baseline for "p" and "y", which made the text sit low in its highlight.
            let font = egui::TextStyle::Button.resolve(ui.style());
            let caps = ui.painter().layout_no_wrap("H".into(), font, vis.text_color()).mesh_bounds;
            let pos = egui::pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - caps.center().y);
            ui.painter().galley(pos, galley, vis.text_color());
        }
        if r.clicked() && !selected {
            *value = v;
            r.mark_changed();
        }
        super::access::click(ui, &r, &name);
        changed |= r.changed();
    }
    changed
}

/// A checkbox inside a table row: looks like egui's, takes clicks, but isn't a Tab stop, so Tab
/// lands on the table (one stop) rather than on every row's box. The table toggles it with Space.
pub fn row_checkbox(ui: &mut Ui, on: bool, label: &str, p: Palette) -> Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, p.text);
    let box_side = ui.spacing().icon_width;
    let gap = ui.spacing().icon_spacing;
    let size = egui::vec2(box_side + gap + galley.size().x, galley.size().y.max(box_side));
    // CLICK without FOCUSABLE: the whole point.
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::CLICK);
    let b =
        Rect::from_min_size(egui::pos2(rect.left(), rect.center().y - box_side / 2.0), egui::vec2(box_side, box_side));
    let v = ui.style().interact(&resp);
    ui.painter().rect(b, 3.0, v.bg_fill, v.bg_stroke, egui::StrokeKind::Inside);
    if on {
        crate::theme::paint_icon(
            ui.painter(),
            crate::theme::icons::CHECK,
            box_side * 0.8,
            b.center(),
            v.fg_stroke.color,
        );
    }
    ui.painter().galley(egui::pos2(b.right() + gap, rect.center().y - galley.size().y / 2.0), galley, p.text);
    resp
}

/// The fill behind a hovered, focused or selected icon or row: full hover colour when selected,
/// a lighter one while the pointer or keyboard is on it, so the two never look the same.
pub fn hover_fill(ui: &Ui, rect: Rect, resp: &Response, selected: bool, p: Palette) {
    if selected {
        ui.painter().rect_filled(rect, 4.0, p.hover);
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, p.hover.gamma_multiply(0.55));
    }
}

/// Draws a bare icon button in `rect` (the button's size; the caller places it and owns `resp`,
/// since the menu button reacts across its whole row and the clear button sits in a text field):
/// the shared hover fill, then `glyph` at `icon_size`. The icon brightens from muted to text
/// colour on hover unless `color` pins it.
pub fn icon_button(
    ui: &Ui,
    rect: Rect,
    resp: &Response,
    glyph: char,
    icon_size: f32,
    color: Option<Color32>,
    p: Palette,
) {
    hover_fill(ui, rect, resp, false, p);
    let c = color.unwrap_or(if resp.hovered() || resp.has_focus() { p.text } else { p.muted });
    crate::theme::paint_icon(ui.painter(), glyph, icon_size, rect.center(), c);
}
