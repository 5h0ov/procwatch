//! A vertical scroll area for menus and panels with small arrows above and below it: hovering one
//! scrolls that way until the end, where the arrow goes. When everything doesn't fit, both arrows
//! have a strip of their own (also while one isn't shown), so they never cover the content and
//! nothing moves when they come and go.
use crate::theme::Palette;
use egui::{pos2, Rect, ScrollArea, Stroke, Ui, Vec2};

/// Height of the strip above and below that shows the arrow and scrolls on hover.
const EDGE: f32 = 16.0;
/// Hover-scroll speed, points per second: quick enough for a long list, slow enough to stop on an item.
const SPEED: f32 = 320.0;

pub fn scroll<R>(ui: &mut Ui, id_salt: &str, max_height: f32, p: Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    let id = ui.scope_id().with(("hover-scroll", id_salt));
    // Whether it all fits is known from the last frame's height.
    let full = max_height.min(ui.available_height());
    let tall = id.with("height");
    let before = ui.data(|d| d.get_temp::<f32>(tall)).unwrap_or(0.0);
    let strips = before > full;
    if strips {
        ui.add_space(EDGE);
    }
    let room = if strips { full - 2.0 * EDGE } else { full };
    let mut area = ScrollArea::vertical().id_salt(id_salt).max_height(room);
    // The offset asked for by last frame's hover; egui applies it as this frame starts.
    if let Some(to) = ui.data_mut(|d| d.remove_temp::<f32>(id)) {
        area = area.vertical_scroll_offset(to);
    }
    let out = area.show(ui, add);
    let rect = out.inner_rect;
    if out.content_size.y != before {
        ui.data_mut(|d| d.insert_temp(tall, out.content_size.y));
        if (out.content_size.y > full) != strips {
            ui.ctx().request_repaint();
        }
    }
    if !strips {
        return out.inner;
    }
    // The area already left the usual gap under itself.
    ui.add_space((EDGE - ui.spacing().item_spacing.y).max(0.0));
    let at = out.state.clamped_offset().y;
    let end = (out.content_size.y - rect.height()).max(0.0);
    let pointer = ui.ctx().pointer_hover_pos();
    // The thumb sits at the right edge; keep the arrows clear of it.
    let x = rect.center().x - ui.spacing().scroll.allocated_width() / 2.0;
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut next = None;
    for (up, room) in [(true, at > 0.5), (false, at < end - 0.5)] {
        if !room {
            continue;
        }
        let zone = if up {
            Rect::from_min_size(pos2(rect.min.x, rect.min.y - EDGE), Vec2::new(rect.width(), EDGE))
        } else {
            Rect::from_min_size(pos2(rect.min.x, rect.max.y), Vec2::new(rect.width(), EDGE))
        };
        let hot = pointer.is_some_and(|q| zone.contains(q));
        chevron(ui, pos2(x, zone.center().y), up, if hot { p.text } else { p.muted });
        if hot {
            let step = SPEED * dt;
            next = Some(if up { (at - step).max(0.0) } else { (at + step).min(end) });
        }
    }
    if let Some(to) = next {
        ui.data_mut(|d| d.insert_temp(id, to));
        // Frames only while actually scrolling; it stops at the end, where the arrow disappears.
        ui.ctx().request_repaint();
    }
    out.inner
}

/// A small open chevron (^ or v), drawn rather than taken from the icon font.
fn chevron(ui: &Ui, c: egui::Pos2, up: bool, color: egui::Color32) {
    let (w, h) = (5.0, 3.0);
    let dy = if up { -h } else { h };
    let pts = vec![pos2(c.x - w, c.y - dy / 2.0), pos2(c.x, c.y + dy / 2.0), pos2(c.x + w, c.y - dy / 2.0)];
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.6, color)));
}
