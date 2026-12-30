//! procwatch draws its own title bar so it matches the rest of the window: the system one is drawn
//! by the OS with its own background, which never matches a blurred or see-through window.
use crate::theme::Palette;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, ViewportCommand};

pub const HEIGHT: f32 = 32.0;
const BUTTON_W: f32 = 46.0;

/// Draws the title bar. True when the update button's "Update settings" was chosen (open Settings).
pub fn show(ui: &mut Ui, p: Palette) -> bool {
    let ctx = ui.ctx().clone();
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let bar = ui.max_rect();

    // The empty part of the bar moves the window; double-click maximizes, like a normal title bar.
    // Not a Tab stop (nor are the caption buttons below): in Windows apps Tab never visits the
    // title bar; Alt+Space and the keyboard shortcuts cover it.
    let drag = ui.interact(bar, ui.scope_id().with("drag"), Sense::CLICK | Sense::DRAG);
    if drag.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }

    ui.painter().text(
        Pos2::new(bar.left() + 14.0, bar.center().y),
        egui::Align2::LEFT_CENTER,
        crate::window_title(),
        egui::FontId::proportional(13.0),
        p.muted,
    );

    let mut x = bar.right();
    for kind in [Button::Close, Button::Maximize(maximized), Button::Minimize] {
        x -= BUTTON_W;
        let rect = Rect::from_min_size(Pos2::new(x, bar.top()), Vec2::new(BUTTON_W, HEIGHT));
        let r = ui.interact(rect, ui.scope_id().with(kind.id()), Sense::CLICK);
        let mut hovered = r.hovered();
        if let Button::Maximize(_) = kind {
            // Windows takes over the pointer here (for Snap layouts), so egui doesn't see the hover.
            let px = rect * ctx.pixels_per_point();
            procwatch_platform::snap::set_button(Some(
                [px.left(), px.top(), px.right(), px.bottom()].map(|v| v.round() as i32),
            ));
            hovered |= procwatch_platform::snap::hovered();
        }
        if hovered {
            let fill = if matches!(kind, Button::Close) { Color32::from_rgb(0xC4, 0x2B, 0x1C) } else { p.hover };
            ui.painter().rect_filled(rect, 0.0, fill);
        }
        let color = if hovered && matches!(kind, Button::Close) { Color32::WHITE } else { p.text };
        kind.paint(ui.painter(), rect.center(), Stroke::new(1.0, color));
        if r.clicked() {
            ctx.send_viewport_cmd(match kind {
                Button::Close => ViewportCommand::Close,
                Button::Maximize(m) => ViewportCommand::Maximized(!m),
                Button::Minimize => ViewportCommand::Minimized(true),
            });
        }
        r.on_hover_text(kind.tooltip());
    }
    update_pill(ui, x, p)
}

/// The update button ending at `right`, while a newer version is waiting: "● Update available",
/// "Downloading… 42%", "● Restart to update", "Update failed · retry"; or "● What's new in 0.2.1" on
/// the first start after an update. Drawn like the caption buttons
/// beside it (full height, flat hover), with only the dot and the download's progress line in the
/// accent colour. A click takes the next step; right-click offers What's new and Update settings.
/// True when Update settings was chosen (open Settings).
fn update_pill(ui: &mut Ui, right: f32, p: Palette) -> bool {
    let Some(pill) = crate::updater::pill() else { return false };
    let bar = ui.max_rect();
    let galley = ui.painter().layout_no_wrap(pill.text.clone(), egui::FontId::proportional(12.5), p.text);
    let (dot_r, gap, pad) = (3.0, 8.0, 14.0);
    let dot_w = if pill.clickable { dot_r * 2.0 + gap } else { 0.0 };
    let w = pad + dot_w + galley.size().x + pad;
    let rect = Rect::from_min_size(Pos2::new(right - w, bar.top()), Vec2::new(w, HEIGHT));
    let r = ui.interact(rect, ui.scope_id().with("update-pill"), Sense::CLICK);
    if r.hovered() && pill.clickable {
        ui.painter().rect_filled(rect, 0.0, p.hover);
    }
    let cy = rect.center().y;
    if pill.clickable {
        ui.painter().circle_filled(Pos2::new(rect.left() + pad + dot_r, cy), dot_r, p.accent);
    }
    ui.painter().galley(Pos2::new(rect.left() + pad + dot_w, cy - galley.size().y / 2.0), galley, p.text);
    if let Some(f) = pill.progress {
        let line = Rect::from_min_size(Pos2::new(rect.left(), rect.bottom() - 2.0), Vec2::new(rect.width() * f, 2.0));
        ui.painter().rect_filled(line, 0.0, p.accent);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
    }
    if r.clicked() && pill.clickable {
        crate::updater::pill_clicked(ui.ctx());
    }
    let mut settings = false;
    r.context_menu(|ui| {
        if crate::widgets::access::button(ui, "What's new").clicked() {
            crate::updater::whats_new();
            ui.close();
        }
        if crate::widgets::access::button(ui, "Update settings").clicked() {
            crate::updater::reveal();
            settings = true;
            ui.close();
        }
    });
    r.on_hover_text(pill.tip);
    settings
}

#[derive(Clone, Copy)]
enum Button {
    Minimize,
    /// Whether the window is maximized now (shows the restore icon).
    Maximize(bool),
    Close,
}

impl Button {
    fn id(self) -> &'static str {
        match self {
            Button::Minimize => "min",
            Button::Maximize(_) => "max",
            Button::Close => "close",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Button::Minimize => "Minimize",
            Button::Maximize(false) => "Maximize",
            Button::Maximize(true) => "Restore",
            Button::Close => "Close",
        }
    }

    /// 10 px glyphs in the style of Windows' own caption buttons.
    fn paint(self, painter: &egui::Painter, c: Pos2, s: Stroke) {
        let h = 5.0;
        match self {
            Button::Minimize => {
                painter.line_segment([Pos2::new(c.x - h, c.y), Pos2::new(c.x + h, c.y)], s);
            }
            Button::Maximize(false) => {
                painter.rect_stroke(Rect::from_center_size(c, Vec2::splat(2.0 * h)), 1.0, s, egui::StrokeKind::Inside);
            }
            Button::Maximize(true) => {
                // Two overlapping squares.
                let back = Rect::from_min_size(Pos2::new(c.x - h + 2.0, c.y - h), Vec2::splat(2.0 * h - 2.0));
                let front = Rect::from_min_size(Pos2::new(c.x - h, c.y - h + 2.0), Vec2::splat(2.0 * h - 2.0));
                painter.line_segment([back.left_top(), back.right_top()], s);
                painter.line_segment([back.right_top(), back.right_bottom()], s);
                painter.rect_stroke(front, 1.0, s, egui::StrokeKind::Inside);
            }
            Button::Close => {
                painter.line_segment([Pos2::new(c.x - h, c.y - h), Pos2::new(c.x + h, c.y + h)], s);
                painter.line_segment([Pos2::new(c.x - h, c.y + h), Pos2::new(c.x + h, c.y - h)], s);
            }
        }
    }
}

/// Without the system frame there are no resize borders, so the outer few pixels start a resize.
/// Call before anything else draws, so the edges win over widgets underneath.
pub fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon, ResizeDirection as D};
    const EDGE: f32 = 5.0;
    let (maximized, pos, pressed) =
        ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.pointer.hover_pos(), i.pointer.primary_pressed()));
    let Some(pos) = pos else { return };
    if maximized {
        return;
    }
    let r = ctx.content_rect();
    let (l, rt, t, b) =
        (pos.x - r.left() < EDGE, r.right() - pos.x < EDGE, pos.y - r.top() < EDGE, r.bottom() - pos.y < EDGE);
    let (dir, icon) = match (l, rt, t, b) {
        (true, _, true, _) => (D::NorthWest, CursorIcon::ResizeNwSe),
        (_, true, _, true) => (D::SouthEast, CursorIcon::ResizeNwSe),
        (_, true, true, _) => (D::NorthEast, CursorIcon::ResizeNeSw),
        (true, _, _, true) => (D::SouthWest, CursorIcon::ResizeNeSw),
        (true, ..) => (D::West, CursorIcon::ResizeHorizontal),
        (_, true, ..) => (D::East, CursorIcon::ResizeHorizontal),
        (_, _, true, _) => (D::North, CursorIcon::ResizeVertical),
        (.., true) => (D::South, CursorIcon::ResizeVertical),
        _ => return,
    };
    ctx.set_cursor_icon(icon);
    if pressed {
        ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
    }
}
