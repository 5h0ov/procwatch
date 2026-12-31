//! The app's dialogs, one look everywhere: the title and what will happen, a close ✕ on the
//! title's line; a hairline; a footer with "Don't ask again" on the left and the buttons on the
//! right (red when the action can't be undone). `confirm` asks before something that can't be
//! undone; `notice` reports a result or an error. Enter takes the main button, Esc, ✕ or a click
//! outside cancels.
use crate::theme::{icons, Palette};
use egui::{Color32, Context, CornerRadius, Frame, Id, Margin, RichText, Sense, Stroke, Ui, Vec2};

const WIDTH: f32 = 400.0;
/// Panels hold paths and command lines: wider than a question.
const PANEL_WIDTH: f32 = 680.0;
/// Inside padding of the header and footer (AlignUI's 20 px sides).
const PAD: i8 = 20;
const RED: Color32 = Color32::from_rgb(0xE5, 0x48, 0x4D);
const BUTTON_H: f32 = 32.0;

/// Asks before something that can't be undone. Call every frame while it should show; returns
/// `Some(true)` for the action, `Some(false)` for Cancel (or ✕, Esc, a click outside), `None`
/// while still open. `skip` adds a "Don't ask again" box (its state lives with the caller).
pub fn confirm(
    ctx: &Context,
    id: &str,
    p: Palette,
    title: &str,
    detail: &str,
    action: &str,
    skip: Option<&mut bool>,
) -> Option<bool> {
    let mut decided = None;
    let closed = frame(ctx, id, p, WIDTH, title, detail, None::<fn(&mut Ui)>, |ui| {
        if let Some(skip) = skip {
            let label = RichText::new("Don't ask again").color(p.muted);
            super::access::add(ui, egui::Checkbox::new(skip, label), "Don't ask again");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, action, Some(RED), p).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                decided = Some(true);
            }
            if button(ui, "Cancel", None, p).clicked() {
                decided = Some(false);
            }
        });
    });
    if closed && decided.is_none() {
        decided = Some(false);
    }
    decided
}

/// A message with OK, and optionally a second button (like "Open folder"). Returns `Some(true)`
/// for the extra button, `Some(false)` once closed, `None` while open. Without a title the
/// message itself is the heading.
pub fn notice(
    ctx: &Context,
    id: &str,
    p: Palette,
    title: Option<&str>,
    msg: &str,
    extra: Option<&str>,
) -> Option<bool> {
    let mut decided = None;
    let (head, body) = match title {
        Some(t) => (t, msg),
        None => (msg, ""),
    };
    let closed = frame(ctx, id, p, WIDTH, head, body, None::<fn(&mut Ui)>, |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, "OK", Some(p.accent), p).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                decided = Some(false);
            }
            if let Some(e) = extra {
                if button(ui, e, None, p).clicked() {
                    decided = Some(true);
                }
            }
        });
    });
    if closed && decided.is_none() {
        decided = Some(false);
    }
    decided
}

/// A larger panel for reading: the same header, ✕ and footer as the other dialogs, with `body`
/// in a scroll area under the header (for content that can run long, like a process's whole
/// command line). Returns true once closed (✕, Esc, a click outside, or `footer` asking to).
pub fn panel(
    ctx: &Context,
    id: &str,
    p: Palette,
    title: &str,
    detail: &str,
    body: impl FnOnce(&mut Ui),
    footer: impl FnOnce(&mut Ui) -> bool,
) -> bool {
    let mut close = false;
    let closed = frame(ctx, id, p, PANEL_WIDTH, title, detail, Some(body), |ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, "Close", Some(p.accent), p).clicked() {
                close = true;
            }
            close |= footer(ui);
        });
    });
    closed || close
}

/// The shared shell. `body` (if any) scrolls under the header; `footer` draws into a
/// left-to-right row. Returns true when closed without a choice (✕, Esc, a click outside).
#[allow(clippy::too_many_arguments)]
fn frame(
    ctx: &Context,
    id: &str,
    p: Palette,
    width: f32,
    title: &str,
    detail: &str,
    body: Option<impl FnOnce(&mut Ui)>,
    footer: impl FnOnce(&mut Ui),
) -> bool {
    let mut x_clicked = false;
    let card = Frame::NONE
        .fill(p.popup)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(16))
        .shadow(egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(90) });
    let resp =
        egui::Modal::new(Id::unique(id)).frame(card).backdrop_color(Color32::from_black_alpha(110)).show(ctx, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            // Header: title and detail; the ✕ sits on the title's line, in the top-right corner.
            let header =
                Frame::NONE.inner_margin(Margin { left: PAD, right: 48, top: PAD, bottom: 16 }).show(ui, |ui| {
                    // Full width even for a short title, so the ✕ (placed from this edge) sits in
                    // the corner rather than beside the title.
                    ui.set_min_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 6.0;
                    ui.label(RichText::new(title).size(15.0).strong().color(p.text));
                    if !detail.is_empty() {
                        ui.label(RichText::new(detail).size(13.0).color(p.muted));
                    }
                });
            let top = header.response.rect;
            // Centred on the title's line (15 pt text is ~20 px tall, starting PAD below the top).
            let x_center = egui::pos2(top.right() - PAD as f32 - 6.0, top.top() + PAD as f32 + 10.0);
            let x_rect = egui::Rect::from_center_size(x_center, Vec2::splat(26.0));
            let x = ui.interact(x_rect, Id::unique((id, "close")), Sense::click()).on_hover_text("Close");
            crate::widgets::controls::icon_button(ui, x_rect, &x, icons::X, 14.0, None, p);
            x_clicked = x.clicked();
            // The body scrolls at most ~60% of the window tall, so the footer always stays in view.
            if let Some(body) = body {
                let max_h = ctx.content_rect().height() * 0.6;
                use crate::widgets::scroll::{scroll, Arrows};
                scroll(ui, id, max_h, p, Arrows::Scroll, |ui| {
                    Frame::NONE.inner_margin(Margin { left: PAD, right: PAD, top: 0, bottom: 16 }).show(ui, body);
                });
            }
            // Hairline, then the footer row.
            let line = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover()).0;
            ui.painter().rect_filled(line, 0.0, p.border);
            Frame::NONE.inner_margin(Margin::symmetric(PAD, 14)).show(ui, |ui| {
                // As tall as the buttons from the start, so "Don't ask again" centres on the same line
                // (a plain row is sized by its first item, the shorter checkbox, which then sat high).
                let row = Vec2::new(ui.available_width(), BUTTON_H);
                ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    footer(ui);
                });
            });
        });
    x_clicked || resp.should_close()
}

/// A footer button: filled with `fill` for the main action, plain otherwise. Same size for all,
/// so a row of them lines up.
pub fn button(ui: &mut Ui, text: &str, fill: Option<Color32>, p: Palette) -> egui::Response {
    let label = RichText::new(text).size(13.0).color(fill.map_or(p.text, crate::theme::text_on));
    let b = egui::Button::new(label).min_size(Vec2::new(84.0, BUTTON_H)).corner_radius(CornerRadius::same(8));
    // Colours go through the visuals, not `Button::fill` (a fixed fill shows no hover or press).
    let base = fill.unwrap_or(p.hover);
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.weak_bg_fill = base;
        w.hovered.weak_bg_fill = base.lerp_to_gamma(Color32::WHITE, 0.12);
        w.active.weak_bg_fill = base.lerp_to_gamma(Color32::BLACK, 0.12);
        for s in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            s.bg_stroke = if fill.is_some() { Stroke::NONE } else { Stroke::new(1.0, p.border) };
            s.expansion = 0.0;
        }
        super::access::add(ui, b, text)
    })
    .inner
}
