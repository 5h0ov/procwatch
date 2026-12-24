//! Keys shared by every list and page: moving a selection, the menu keys, and the one rule they
//! all follow (nothing fires while a menu or dialog is open, or while typing), so each list
//! behaves the same and none of them re-implements it.
use egui::{Id, Key, Modifiers, Rect, Response, Sense, Ui};

/// Makes a mouse click set where Tab continues from, as in Windows apps: clicking "Flat" then
/// pressing Tab moves to the next control after it. egui gives focus on click only to text
/// fields, so after any other click Tab started again from the top of the window. A click on
/// nothing focusable (empty space, a chart) keeps focus where it was, unless that was a text field
/// (clicking away from a search should still leave it). Call once per frame, after drawing.
pub fn follow_clicks(ctx: &egui::Context) {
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
                ctx.memory_mut(|m| m.request_focus(id));
            }
        }
        None => {}
    }
}

/// Rows a Page Up / Page Down moves.
const PAGE: usize = 15;

/// Whether page-level keys may act: no dialog or menu is open and no text field has the keyboard
/// (Delete or an arrow in a search box edits the text, not the list).
pub fn free(ctx: &egui::Context) -> bool {
    !ctx.any_popup_open() && ctx.memory(|m| m.top_modal_layer().is_none()) && !ctx.text_edit_focused()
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
    const KEYS: [Key; 6] = [Key::ArrowDown, Key::ArrowUp, Key::PageDown, Key::PageUp, Key::Home, Key::End];
    ui.input_mut(|i| {
        for k in KEYS {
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

/// The temp-data slot remembering that `popup`'s menu was opened from the keyboard, holding what
/// had focus before (it gets focus back when the menu closes).
fn keyed(popup: Id) -> Id {
    popup.with("keyboard")
}

/// Opens `resp`'s right-click menu (drawn by `row_menu`) as if right-clicked, for the keyboard.
pub fn open_menu(resp: &Response) {
    let popup = egui::Popup::default_response_id(resp);
    let back = resp.ctx.memory(|m| m.focused());
    resp.ctx.data_mut(|d| d.insert_temp(keyed(popup), (back, true)));
    egui::Popup::open_id(&resp.ctx, popup);
}

/// `resp`'s right-click menu, which the keyboard opens too: the Menu key or Shift+F10 while `resp`
/// has focus, or a list calling `open_menu`. Opened that way it sits under the row (there's no
/// pointer position to use), its first entry takes focus so ↑/↓, Enter and Esc work in it, and
/// focus goes back where it was when it closes.
pub fn row_menu(resp: &Response, add: impl FnOnce(&mut Ui)) {
    let ctx = resp.ctx.clone();
    if resp.has_focus() && free(&ctx) && menu_key(&ctx) {
        open_menu(resp);
    }
    let popup = egui::Popup::default_response_id(resp);
    let slot = keyed(popup);
    if resp.secondary_clicked() {
        ctx.data_mut(|d| d.remove::<(Option<Id>, bool)>(slot));
    }
    let Some((back, first)) = ctx.data(|d| d.get_temp::<(Option<Id>, bool)>(slot)) else {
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
            ui.ctx().data_mut(|d| d.insert_temp(slot, (back, false)));
        }
        add(ui);
    });
    if shown.is_none() {
        ctx.data_mut(|d| d.remove::<(Option<Id>, bool)>(slot));
        if let Some(b) = back {
            ctx.memory_mut(|m| m.request_focus(b));
        }
    }
}
