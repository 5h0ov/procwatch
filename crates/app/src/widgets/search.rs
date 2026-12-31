//! The search field every page uses: an icon, a soft hover, an accent ring while typing, a clear
//! button, Esc to clear and Ctrl+F to jump in. One widget, so every page's search looks and
//! behaves the same.
use crate::theme::{icons, paint_icon, Palette};
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, Vec2};

const HEIGHT: f32 = 30.0;
const RADIUS: u8 = 8;

/// Draws the field `width` wide with `hint` while empty. Returns its response (`changed()` when
/// the text changed).
pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32, p: Palette) -> egui::Response {
    // In its own fixed-size box: the text box is placed inside the field afterwards, and placing it
    // straight in the caller's row moved the row's cursor back to the text's end, so the next
    // button ("By app") was drawn on top of the field's right side.
    ui.allocate_ui_with_layout(Vec2::new(width, HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        field(ui, text, hint, width, p)
    })
    .inner
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, width: f32, p: Palette) -> egui::Response {
    let (rect, frame) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::click());
    let id = frame.id.with("edit");
    let focused = ui.memory(|m| m.has_focus(id));
    // Ctrl+F, or / when not typing elsewhere: one search per page, so it's this one. Not under a
    // dialog. Clicking anywhere on the field (the icon, the padding) puts the cursor in, not only
    // on the text.
    let ctx = ui.ctx().clone();
    let no_modal = ctx.memory(|m| m.top_modal_layer().is_none());
    let slash_ok = !focused && super::keys::free(&ctx);
    let jump = no_modal
        && ctx.input_mut(|i| {
            i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)
                || (slash_ok && i.consume_key(egui::Modifiers::NONE, egui::Key::Slash))
        });
    if frame.clicked() || jump {
        ui.memory_mut(|m| m.request_focus(id));
    }
    // egui drops a text field's focus on Esc before the field is drawn, so ask about last frame.
    let escaped = ui.memory(|m| m.had_focus_last_frame(id)) && ui.input(|i| i.key_pressed(egui::Key::Escape));
    let hovered = frame.hovered() || ui.rect_contains_pointer(rect);
    // Eased, so the field fades between states instead of snapping.
    let h = ui.ctx().animate_bool_with_time(id.with("hover"), hovered || focused, 0.12);
    let f = ui.ctx().animate_bool_with_time(id.with("focus"), focused, 0.12);

    let painter = ui.painter();
    let r = CornerRadius::same(RADIUS);
    if f > 0.0 {
        // A soft ring outside the border, like a focus halo.
        painter.rect_stroke(
            rect.expand(2.0),
            r,
            Stroke::new(3.0, p.accent.gamma_multiply(0.25 * f)),
            StrokeKind::Inside,
        );
    }
    let fill = lerp(p.card, p.hover, h * 0.6);
    let border = lerp(lerp(p.border, p.text.gamma_multiply(0.35), h), p.accent, f);
    painter.rect(rect, r, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    let icon_c = lerp(p.muted, p.text, f.max(h * 0.5));
    paint_icon(painter, icons::SEARCH, 14.0, rect.left_center() + Vec2::new(16.0, 0.0), icon_c);

    // The clear button takes the right end while there's text.
    let clear = Rect::from_center_size(rect.right_center() - Vec2::new(15.0, 0.0), Vec2::splat(20.0));
    let edit_rect = Rect::from_min_max(
        rect.min + Vec2::new(30.0, 0.0),
        egui::pos2(if text.is_empty() { rect.right() - 10.0 } else { clear.left() - 4.0 }, rect.bottom()),
    );
    let resp = ui.put(
        edit_rect,
        egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(egui::RichText::new(hint).color(p.muted))
            // No frame of its own: the field above is the frame.
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(edit_rect.width()),
    );
    super::access::focus(ui, rect, id, "Search");
    super::keys::search_box(ui.ctx(), id);
    // Esc clears the search and stays in it; Esc in an empty search leaves it.
    if escaped && !text.is_empty() {
        text.clear();
        ui.memory_mut(|m| m.request_focus(id));
    }
    if !text.is_empty() {
        let c = ui.interact(clear, id.with("clear"), Sense::click()).on_hover_text("Clear");
        super::controls::icon_button(ui, clear, &c, icons::X, 13.0, None, p);
        if c.clicked() {
            text.clear();
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    if hovered && !focused {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    resp
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}
