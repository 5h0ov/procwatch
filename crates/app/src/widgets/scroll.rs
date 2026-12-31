//! The app's scroll areas. `area` is any vertical one, with the keyboard: the keys scroll it, and a
//! control that gets focus inside it is scrolled into view. `scroll` is the one for menus and panels,
//! with small arrows above and below it: hovering one scrolls that way until the end, where the arrow
//! goes. When everything doesn't fit, both arrows have a strip of their own (also while one isn't
//! shown), so they never cover the content and nothing moves when they come and go.
use crate::theme::Palette;
use egui::scroll_area::ScrollAreaOutput;
use egui::{pos2, Context, Id, Key, LayerId, Order, Rect, ScrollArea, Stroke, Ui, Vec2};

/// What ↑/↓ do in an area while nothing in it has focus.
#[derive(Clone, Copy, PartialEq)]
pub enum Arrows {
    Scroll,
    /// They pick a row (see `keys::start_at`); only Page Up/Down, Home and End scroll.
    Rows,
    /// No key scrolls it: the sidebar, so Page Down there scrolls the page. It still follows focus.
    Off,
}

/// Points one press of ↑ or ↓ scrolls.
const STEP: f32 = 48.0;

/// An area whose content doesn't fit.
#[derive(Clone, Copy)]
struct Tall {
    id: Id,
    rect: Rect,
    layer: LayerId,
    height: f32,
    arrows: Arrows,
}

#[derive(Clone, Default)]
struct Areas {
    /// Drawn so far this frame.
    frame: Vec<Tall>,
    lists: bool,
    /// The one the keys scroll, from last frame: the one under the pointer, or else the biggest.
    target: Option<Tall>,
    /// With nothing focused the keys scroll too. Off when the page has a list, which gets them then
    /// (unless the pointer is over the area).
    idle: bool,
    /// What had focus last frame: only a change of focus scrolls.
    focused: Option<Id>,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Areas) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default(Id::unique("scroll-areas"))))
}

/// Tells the areas there's a list on the page (see `keys::list_stop`).
pub fn list_shown(ctx: &Context) {
    with(ctx, |a| a.lists = true);
}

/// Whether ↑/↓ scroll something right now when nothing has focus, rather than going to a list.
pub fn takes_arrows(ctx: &Context) -> bool {
    with(ctx, |a| a.idle && a.target.is_some_and(|t| t.arrows == Arrows::Scroll))
}

/// Picks what the keys scroll next frame. Called by `keys::end`.
pub fn end(ctx: &Context) {
    let modal = ctx.memory(|m| m.top_modal_layer());
    let popup = ctx.any_popup_open();
    let focused = ctx.memory(|m| m.focused());
    let pointer = ctx.pointer_hover_pos();
    with(ctx, |a| {
        let mut reachable = std::mem::take(&mut a.frame);
        reachable.retain(|t| match modal {
            Some(m) => t.layer == m,
            None => (t.layer.order == Order::Foreground) == popup,
        });
        // The innermost one under the pointer is drawn (and so registered) before the one around it.
        let hovered = pointer.and_then(|at| reachable.iter().find(|t| t.rect.contains(at)).copied());
        let lists = std::mem::take(&mut a.lists) && modal.is_none();
        a.idle = hovered.is_some() || !lists;
        a.target = hovered.or_else(|| reachable.into_iter().max_by(|a, b| a.rect.area().total_cmp(&b.rect.area())));
        a.focused = focused;
    });
}

/// Uses up the keys that scroll area `id`, and returns how far to move its content.
fn by_keys(ui: &Ui, id: Id, arrows: Arrows) -> f32 {
    let ctx = ui.ctx();
    let (target, idle) = with(ctx, |a| (a.target.filter(|t| t.id == id), a.idle));
    let Some(t) = target.filter(|_| !ctx.text_edit_focused()) else { return 0.0 };
    let focused = ctx.memory(|m| m.focused());
    // In a dialog there's nothing for ↑/↓ but its text; Tab goes through the buttons. Elsewhere they
    // move on from whatever has focus, and in a menu they go through its entries.
    let dialog = ctx.memory(|m| m.top_modal_layer()) == Some(ui.layer_id());
    if !dialog && focused.map_or(!idle, |f| super::keys::is_list(ctx, f)) {
        return 0.0;
    }
    let menu = !dialog && t.layer.order == Order::Foreground;
    let arrows = arrows == Arrows::Scroll && !menu && (dialog || focused.is_none());
    let pressed = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    let page = ui.clip_rect().height() * 0.9;
    let mut by = 0.0;
    for (key, step) in [(Key::ArrowUp, STEP), (Key::ArrowDown, -STEP)] {
        if arrows && pressed(key) {
            by += step;
            // Or egui would also move focus that way.
            ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
        }
    }
    for (key, step) in [(Key::PageUp, page), (Key::PageDown, -page), (Key::Home, t.height), (Key::End, -t.height)] {
        if pressed(key) {
            by += step;
        }
    }
    by
}

/// Scrolls to the control that just got focus (Tab, arrows), if it's in this area and out of view.
fn reveal(ui: &Ui) {
    let ctx = ui.ctx();
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    if with(ctx, |a| a.focused) == Some(id) || super::keys::is_list(ctx, id) {
        return;
    }
    let Some(r) = ctx.read_response(id).filter(|r| r.layer_id == ui.layer_id()) else { return };
    if ui.min_rect().contains(r.rect.center()) && r.rect.height() < ui.clip_rect().height() {
        ui.scroll_to_rect(r.rect.expand(8.0), None);
    }
}

/// Shows `area` with the keyboard: ↑/↓ (see `Arrows`), Page Up/Down, Home and End scroll it, and it
/// follows focus.
pub fn area<R>(ui: &mut Ui, area: ScrollArea, arrows: Arrows, add: impl FnOnce(&mut Ui) -> R) -> ScrollAreaOutput<R> {
    let mut id = None;
    let out = area.show(ui, |ui| {
        id = Some(ui.unique_id());
        let by = by_keys(ui, ui.unique_id(), arrows);
        let r = add(ui);
        reveal(ui);
        // After the content, or a scroll area inside it would move instead.
        if by != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, by));
        }
        r
    });
    if let Some(id) = id.filter(|_| arrows != Arrows::Off && out.content_size.y > out.inner_rect.height() + 1.0) {
        let (rect, layer, height) = (out.inner_rect, ui.layer_id(), out.content_size.y);
        with(ui.ctx(), |a| a.frame.push(Tall { id, rect, layer, height, arrows }));
    }
    out
}

/// `area` filling the space it's given: a page's or a card's content.
pub fn fill<R>(ui: &mut Ui, id_salt: impl egui::AsIdSalt, add: impl FnOnce(&mut Ui) -> R) -> R {
    let all = ScrollArea::vertical().id_salt(id_salt).auto_shrink([false, false]);
    area(ui, all, Arrows::Scroll, add).inner
}

/// Height of the strip above and below that shows the arrow and scrolls on hover.
const EDGE: f32 = 16.0;
/// Hover-scroll speed, points per second: quick enough for a long list, slow enough to stop on an item.
const SPEED: f32 = 320.0;

pub fn scroll<R>(
    ui: &mut Ui,
    id_salt: &str,
    max_height: f32,
    p: Palette,
    arrows: Arrows,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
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
    let mut shown = ScrollArea::vertical().id_salt(id_salt).max_height(room);
    // The offset asked for by last frame's hover; egui applies it as this frame starts.
    if let Some(to) = ui.data_mut(|d| d.remove_temp::<f32>(id)) {
        shown = shown.vertical_scroll_offset(to);
    }
    let out = area(ui, shown, arrows, add);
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
        let hot = ui.rect_contains_pointer(zone);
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
