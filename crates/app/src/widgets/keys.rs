//! Keys shared by every list and page: moving a selection, the menu keys, and the one rule they
//! all follow (nothing fires while a menu or dialog is open, or while typing), so each list
//! behaves the same and none of them re-implements it.
use egui::{Id, Key, Modifiers, Rect, Response, Sense, Ui};

/// Makes a mouse click set where Tab continues from, as in Windows apps: clicking "Flat" then
/// pressing Tab moves to the next control after it. egui gives focus on click only to text
/// fields, so after any other click Tab started again from the top of the window. A click on
/// nothing focusable (empty space, a chart) keeps focus where it was, unless that was a text field
/// (clicking away from a search should still leave it) or a list (see `list_stop`).
fn follow_clicks(ctx: &egui::Context) {
    let last_id = Id::unique("keys-last-focus");
    if let Some(id) = ctx.interaction_snapshot(|s| s.clicked) {
        if ctx.read_response(id).is_some_and(|r| r.sense.contains(Sense::FOCUSABLE)) {
            ctx.memory_mut(|m| m.request_focus(id));
            ctx.data_mut(|d| d.insert_temp(last_id, (id, false)));
            return;
        }
    }
    let now = ctx.memory(|m| m.focused());
    match now {
        Some(id) => {
            // Read before taking the data lock (egui's context isn't re-entrant).
            let typing = ctx.text_edit_focused();
            ctx.data_mut(|d| d.insert_temp(last_id, (id, typing)));
        }
        None if ctx.input(|i| i.pointer.any_pressed()) => {
            if let Some((id, false)) = ctx.data(|d| d.get_temp::<(Id, bool)>(last_id)) {
                if kind(ctx, id) != Some(Kind::List) {
                    ctx.memory_mut(|m| m.request_focus(id));
                }
            }
        }
        None => {}
    }
}

/// Everything about focus that needs the whole frame drawn first. Call once per frame, after drawing.
pub fn end(ctx: &egui::Context) {
    follow_clicks(ctx);
    let open = ctx.any_popup_open();
    ctx.data_mut(|d| d.insert_temp(menu_open_id(), open));
    lend_focus(ctx, open);
    super::scroll::end(ctx);
}

/// Focusable things that other keys need to recognise.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    List,
    Search,
}

fn kind(ctx: &egui::Context, id: Id) -> Option<Kind> {
    ctx.data(|d| d.get_temp(id.with("keys-kind")))
}

/// Whether `id` is a list's Tab stop (see `list_stop`).
pub fn is_list(ctx: &egui::Context, id: Id) -> bool {
    kind(ctx, id) == Some(Kind::List)
}

/// Marks `id` as a search box: ↓ in it moves into the page's list.
pub fn search_box(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(id.with("keys-kind"), Kind::Search));
}

/// What gets focus back once the open menu or dialog closes.
fn back_id() -> Id {
    Id::unique("keys-focus-back")
}

/// A list keeps the arrow keys while it has focus, so a menu or dialog in front of it never got
/// them. It gives focus up while one is open and gets it back afterwards, unless something else was
/// clicked in the meantime.
fn lend_focus(ctx: &egui::Context, menu: bool) {
    let back = ctx.data(|d| d.get_temp::<Id>(back_id()));
    let focused = ctx.memory(|m| m.focused());
    if menu || ctx.memory(|m| m.top_modal_layer().is_some()) {
        if let Some(list) = focused.filter(|&f| is_list(ctx, f)) {
            ctx.memory_mut(|m| m.surrender_focus(list));
            ctx.data_mut(|d| d.insert_temp(back_id(), list));
        } else if let (Some(b), Some(pos)) = (back, ctx.pointer_interact_pos()) {
            // Pressed somewhere else on the page: the user has moved on from it.
            let on_page = ctx.layer_id_at(pos).is_none_or(|l| l.order < egui::Order::Foreground);
            let elsewhere = ctx.read_response(b).is_none_or(|r| !r.rect.contains(pos));
            if on_page && elsewhere && ctx.input(|i| i.pointer.any_pressed()) {
                ctx.data_mut(|d| d.remove::<Id>(back_id()));
            }
        }
    } else if let Some(b) = back {
        ctx.data_mut(|d| d.remove::<Id>(back_id()));
        // What still has focus may be an entry of the menu that just closed.
        let gone = |f| ctx.read_response(f).is_none_or(|r| r.layer_id.order == egui::Order::Foreground);
        if focused.is_none_or(gone) {
            ctx.memory_mut(|m| m.request_focus(b));
            ctx.request_repaint();
        }
    }
}

/// Rows a Page Up / Page Down moves.
const PAGE: usize = 15;

/// Whether page-level keys may act: no dialog or menu is open and no text field has the keyboard
/// (Delete or an arrow in a search box edits the text, not the list).
///
/// Whether a menu is open is asked at the end of each frame: egui forgets it when a frame starts, so
/// a list drawn before its menu was told there was none, and moved behind it.
pub fn free(ctx: &egui::Context) -> bool {
    let menu = ctx.any_popup_open() || ctx.data(|d| d.get_temp(menu_open_id())).unwrap_or(false);
    !menu && ctx.memory(|m| m.top_modal_layer().is_none()) && !ctx.text_edit_focused()
}

fn menu_open_id() -> Id {
    Id::unique("keys-menu-open")
}

const MOVES: [Key; 6] = [Key::ArrowDown, Key::ArrowUp, Key::PageDown, Key::PageUp, Key::Home, Key::End];

/// The list that last had focus: on a page with several, the one the keys go back to.
fn last_list_id() -> Id {
    Id::unique("keys-last-list")
}

/// Whether list `id` gets this frame's keys: it has focus, or nothing does and a key that moves
/// through a list was pressed, or ↓ was pressed in the search box. In the last two it takes focus,
/// so the keys work without clicking the list first. Ask before drawing the list.
pub fn list_has_keys(ui: &Ui, id: Id) -> bool {
    let ctx = ui.ctx();
    let focused = ctx.memory(|m| m.focused());
    if focused == Some(id) {
        ctx.data_mut(|d| d.insert_temp(last_list_id(), id));
        return free(ctx);
    }
    let plain = |k| ctx.input(|i| !i.modifiers.any() && i.key_pressed(k));
    let wanted = match focused {
        None => free(ctx) && !super::scroll::takes_arrows(ctx) && MOVES.into_iter().any(plain),
        Some(f) => {
            kind(ctx, f) == Some(Kind::Search) && ctx.memory(|m| m.top_modal_layer().is_none()) && plain(Key::ArrowDown)
        }
    };
    let last = ctx.data(|d| d.get_temp::<Id>(last_list_id()));
    let other = last.is_some_and(|l| l != id && ctx.read_response(l).is_some());
    if !wanted || other {
        return false;
    }
    take_focus(ctx, id);
    true
}

/// For a list made of separate controls: gives `first` focus when ↓ or ↑ is pressed with nothing
/// focused (egui's arrows only move on from something that has it).
pub fn start_at(first: &Response) {
    let ctx = &first.ctx;
    let pressed = ctx.input(|i| !i.modifiers.any() && (i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowUp)));
    if pressed && free(ctx) && ctx.memory(|m| m.focused()).is_none() {
        take_focus(ctx, first.id);
    }
}

/// Focuses `id` for the key pressed now, which must not also move focus on from it.
fn take_focus(ctx: &egui::Context, id: Id) {
    ctx.memory_mut(|m| {
        m.request_focus(id);
        m.move_focus(egui::FocusDirection::None);
    });
}

/// The new selection for one key, in a list of `len` rows with `at` selected: ↑/↓ one row,
/// Page Up/Down a page, Home/End or Ctrl+↑/↓ the ends. Nothing selected (or the selected row
/// went away): any move starts at the top.
fn step(key: Key, ctrl: bool, at: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (key, ctrl) {
        (Key::Home, _) | (Key::ArrowUp, true) => 0,
        (Key::End, _) | (Key::ArrowDown, true) => last,
        (Key::ArrowDown, false) => at.map_or(0, |i| (i + 1).min(last)),
        (Key::ArrowUp, false) => at.map_or(0, |i| i.saturating_sub(1)),
        (Key::PageDown, _) => at.map_or(0, |i| (i + PAGE).min(last)),
        (Key::PageUp, _) => at.map_or(0, |i| i.saturating_sub(PAGE)),
        _ => return None,
    })
}

/// Consumes a selection-moving key (see `step`) and returns the row to move to, and whether Shift
/// was held (extend the selection from its anchor instead of replacing it).
pub fn list_step(ui: &Ui, at: Option<usize>, len: usize) -> Option<(usize, bool)> {
    ui.input_mut(|i| {
        for k in MOVES {
            for (ctrl, shift) in [(false, false), (true, false), (false, true), (true, true)] {
                let mut m = if ctrl { Modifiers::COMMAND } else { Modifiers::NONE };
                if shift {
                    m |= Modifiers::SHIFT;
                }
                if i.consume_key(m, k) {
                    return step(k, ctrl, at, len).map(|to| (to, shift));
                }
            }
        }
        None
    })
}

/// Ctrl+A (select every row), consumed.
pub fn select_all(ui: &Ui) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
}

/// The Menu key or Shift+F10 (Windows' keyboard right-click), consumed.
pub fn menu_key(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Menu) || i.consume_key(Modifiers::SHIFT, Key::F10))
}

/// Ctrl+C. egui turns it into a copy event rather than a key, so look for that.
pub fn copy_pressed(ui: &Ui) -> bool {
    ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)))
}

/// A list's single Tab stop over `rect` (its rows take clicks, not focus, so Tab doesn't walk
/// every row). While it has focus the arrow keys stay in the list instead of moving to the
/// nearest button; Tab and Esc still leave. `row_clicked`: a row was clicked this frame, which
/// focuses the list so the keys work on it straight after (egui drops focus on clicks on things
/// that can't take it, as rows can't). A click anywhere outside (another card, empty space) lets
/// go, so Delete never acts on a list the user has moved on from.
pub fn list_stop(ui: &Ui, rect: Rect, id: Id, row_clicked: bool) -> Response {
    let resp = ui.interact(rect, id, Sense::focusable_noninteractive());
    ui.data_mut(|d| d.insert_temp(id.with("keys-kind"), Kind::List));
    super::scroll::list_shown(ui.ctx());
    // Its access key (Alt, then L) moves into the list.
    super::access::focus(ui, rect, id, "List");
    let keep = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false };
    let outside =
        ui.input(|i| i.pointer.any_pressed()) && !ui.ctx().pointer_interact_pos().is_some_and(|p| rect.contains(p));
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(id, keep);
        if row_clicked {
            m.request_focus(id);
        } else if outside {
            m.surrender_focus(id);
        }
    });
    resp
}

/// The temp-data slot remembering that `popup`'s menu was opened from the keyboard, and whether its
/// first entry still has to get focus.
fn keyed(popup: Id) -> Id {
    popup.with("keyboard")
}

/// Opens `resp`'s right-click menu (drawn by `row_menu`) as if right-clicked, for the keyboard.
pub fn open_menu(resp: &Response) {
    let popup = egui::Popup::default_response_id(resp);
    let back = resp.ctx.memory(|m| m.focused());
    resp.ctx.data_mut(|d| {
        d.insert_temp(keyed(popup), true);
        if let Some(b) = back {
            d.insert_temp(back_id(), b);
        }
    });
    egui::Popup::open_id(&resp.ctx, popup);
}

/// `resp`'s right-click menu, which the keyboard opens too: the Menu key or Shift+F10 while `resp`
/// has focus, or a list calling `open_menu`. Opened that way it sits under the row (there's no
/// pointer position to use) and its first entry takes focus. Either way ↑/↓, Enter and Esc work in
/// it, and focus goes back where it was when it closes (see `lend_focus`).
pub fn row_menu(resp: &Response, add: impl FnOnce(&mut Ui)) {
    let ctx = resp.ctx.clone();
    if resp.has_focus() && free(&ctx) && menu_key(&ctx) {
        open_menu(resp);
    }
    let slot = keyed(egui::Popup::default_response_id(resp));
    if resp.secondary_clicked() {
        ctx.data_mut(|d| d.remove::<bool>(slot));
    }
    let Some(first) = ctx.data(|d| d.get_temp::<bool>(slot)) else {
        resp.context_menu(add);
        return;
    };
    let shown = egui::Popup::menu(resp).open_memory(None).show(|ui| {
        if first {
            // Give the menu's first entry focus: with nothing focused, "next" lands on the next
            // widget asking for it, which is the first one drawn below.
            ui.memory_mut(|m| {
                if let Some(f) = m.focused() {
                    m.surrender_focus(f);
                }
                m.move_focus(egui::FocusDirection::Next);
            });
            ui.ctx().data_mut(|d| d.insert_temp(slot, false));
        }
        add(ui);
    });
    if shown.is_none() {
        ctx.data_mut(|d| d.remove::<bool>(slot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::columns::{Col, Column, SortState, Table};
    use crate::widgets::select::Selection;
    use egui::{pos2, Event, PointerButton, Pos2};

    const ROWS: usize = 10;

    /// Draws one frame with `events`, and the end-of-frame work the app does.
    fn frame(ctx: &egui::Context, events: Vec<Event>, draw: &mut dyn FnMut(&mut Ui)) {
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(600.0, 400.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            draw(ui);
            end(ui.ctx());
        });
        // Nothing draws the frame here, and egui panics if its textures are dropped unused.
        out.textures_delta.clear();
    }

    fn press(key: Key) -> Vec<Event> {
        let e = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        vec![e(true), e(false)]
    }

    fn button(pos: Pos2, button: PointerButton, pressed: bool) -> Vec<Event> {
        vec![Event::PointerMoved(pos), Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]
    }

    fn palette() -> crate::theme::Palette {
        crate::theme::default_palette(true, [255, 200, 0])
    }

    fn row_id(i: usize) -> Id {
        Id::unique(("keys-test-row", i))
    }

    /// A table whose rows have a right-click menu, as on Installed apps.
    fn table(ui: &mut Ui, key: &str) {
        let cols = [Col::text("Name", Column::remainder())];
        let sort = SortState { col: 0, asc: true };
        let cell = |ui: &mut Ui, r: usize, _: usize| {
            ui.label(format!("row {r}"));
        };
        Table::new(key, &cols).keyboard(&row_id).show(ui, sort, palette(), ROWS, cell, |_, resp| {
            row_menu(&resp, |ui| {
                let _ = ui.button("Copy");
                let _ = ui.button("Search online");
            });
        });
    }

    fn selected(ctx: &egui::Context, key: &str) -> Vec<usize> {
        let id = crate::widgets::columns::selection_id(key);
        ctx.data(|d| d.get_temp::<Selection<Id>>(id)).unwrap_or_default().indices(ROWS, row_id)
    }

    fn context() -> egui::Context {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        ctx
    }

    // Right-clicking a row while the list didn't have focus selected the first row instead. And with
    // the menu open, the arrows moved the list behind it (or did nothing) rather than going through
    // the menu, and after Esc they did nothing at all.
    #[test]
    fn right_click_selects_that_row_and_the_menu_gets_the_arrows() {
        let ctx = context();
        let mut draw = |ui: &mut Ui| table(ui, "keys-test-menu");
        let list = crate::widgets::columns::selection_id("keys-test-menu");
        let focused = || ctx.memory(|m| m.focused());
        for _ in 0..3 {
            frame(&ctx, vec![], &mut draw);
        }
        // The fifth row or so: anything but the first.
        let at = pos2(60.0, 140.0);
        frame(&ctx, button(at, PointerButton::Secondary, true), &mut draw);
        frame(&ctx, button(at, PointerButton::Secondary, false), &mut draw);
        let row = selected(&ctx, "keys-test-menu");
        assert!(row.len() == 1 && row[0] > 0, "{row:?}");
        for _ in 0..3 {
            frame(&ctx, vec![], &mut draw);
        }
        assert_eq!(selected(&ctx, "keys-test-menu"), row);

        frame(&ctx, press(Key::ArrowDown), &mut draw);
        frame(&ctx, vec![], &mut draw);
        assert_eq!(selected(&ctx, "keys-test-menu"), row, "the list moved behind the menu");
        let entry = focused().and_then(|f| ctx.read_response(f)).expect("nothing in the menu has focus");
        assert_eq!(entry.layer_id.order, egui::Order::Foreground);

        frame(&ctx, press(Key::Escape), &mut draw);
        for _ in 0..3 {
            frame(&ctx, vec![], &mut draw);
        }
        assert_eq!(focused(), Some(list), "the list gets the keys back");
        frame(&ctx, press(Key::ArrowDown), &mut draw);
        assert_eq!(selected(&ctx, "keys-test-menu"), [row[0] + 1]);
    }

    // With nothing focused (a page just opened, or after Esc) the arrows did nothing until the list
    // was clicked. A press on the page away from the list still lets go of it, so Delete can't act on
    // a list the user has left.
    #[test]
    fn arrows_reach_the_list_without_a_click() {
        let ctx = context();
        let mut draw = |ui: &mut Ui| {
            ui.set_max_height(330.0);
            table(ui, "keys-test-idle");
        };
        frame(&ctx, vec![], &mut draw);
        frame(&ctx, press(Key::ArrowDown), &mut draw);
        frame(&ctx, press(Key::ArrowDown), &mut draw);
        assert_eq!(selected(&ctx, "keys-test-idle"), [1]);
        let away = pos2(300.0, 395.0);
        // While the button is still down, too: a long press isn't a click.
        for down in [true, false] {
            frame(&ctx, button(away, PointerButton::Primary, down), &mut draw);
            assert_eq!(ctx.memory(|m| m.focused()), None);
        }
    }

    // The changelog could only be read with the wheel: no key scrolled a dialog. And a list behind it
    // must not move instead.
    #[test]
    fn arrows_scroll_a_dialog_and_not_the_list_behind_it() {
        let ctx = context();
        let top = std::cell::Cell::new(0.0);
        let mut draw = |ui: &mut Ui| {
            table(ui, "keys-test-dialog");
            let body = |ui: &mut Ui| {
                top.set(ui.min_rect().top());
                for i in 0..60 {
                    ui.label(format!("line {i}"));
                }
            };
            crate::widgets::dialog::panel(ui.ctx(), "keys-test-panel", palette(), "What's new", "", body, |_| false);
        };
        for _ in 0..4 {
            frame(&ctx, vec![], &mut draw);
        }
        let start = top.get();
        frame(&ctx, press(Key::ArrowDown), &mut draw);
        for _ in 0..60 {
            frame(&ctx, vec![], &mut draw);
        }
        assert!(top.get() < start - 20.0, "{start} -> {}", top.get());
        assert!(selected(&ctx, "keys-test-dialog").is_empty());
        frame(&ctx, press(Key::Home), &mut draw);
        for _ in 0..60 {
            frame(&ctx, vec![], &mut draw);
        }
        assert!((top.get() - start).abs() < 1.0, "{start} -> {}", top.get());
    }

    // Tab went to controls further down a page without bringing them into view.
    #[test]
    fn tab_brings_the_control_into_view() {
        let ctx = context();
        let last = std::cell::Cell::new(Rect::NOTHING);
        let mut draw = |ui: &mut Ui| {
            crate::widgets::scroll::fill(ui, "keys-test-page", |ui| {
                let _ = ui.button("first");
                ui.add_space(900.0);
                last.set(ui.button("last").rect);
            });
        };
        frame(&ctx, vec![], &mut draw);
        for _ in 0..2 {
            frame(&ctx, press(Key::Tab), &mut draw);
        }
        for _ in 0..60 {
            frame(&ctx, vec![], &mut draw);
        }
        assert!(last.get().bottom() <= 400.0, "{:?}", last.get());
    }
}
