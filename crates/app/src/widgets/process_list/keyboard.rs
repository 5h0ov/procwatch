//! The process list's keys, as in Task Manager: moving the selection, opening and closing rows,
//! Delete to end a task, the menu keys, Ctrl+C, and Tab from the search into the list.
use super::{proc_id, ProcId};
use crate::widgets::keys;
use crate::widgets::select::Selection;
use egui::{Key, Ui};
use procwatch_core::actions::{CopyWhat, ProcessAction};
use procwatch_core::model::Pid;
use procwatch_core::view::VisibleRow;

/// What a key asked the list to do.
#[derive(Default)]
pub(super) struct Keys {
    /// The row to scroll to.
    pub scroll_to: Option<usize>,
    pub action: Option<ProcessAction>,
    /// Rows to open (true) or close (false).
    pub toggle: Option<(Vec<Pid>, bool)>,
    /// Open the selected row's right-click menu.
    pub menu: bool,
}

/// The shared list keys (`keys::list_step`: ↑/↓, Page Up/Down, Home/End, Ctrl+↑/↓) move the
/// selection; → opens a row, ← closes it or goes to its parent, Shift+→ / Shift+← open or close
/// everything under it, Enter opens a row, Delete ends the task, the Menu key or Shift+F10 opens
/// its menu, Ctrl+C copies its name, and Tab from the search goes to the list. Only while the
/// list has the keys (`list_focused`: focused, nothing typing, no menu or dialog open).
pub(super) fn keyboard(
    sel: &mut Selection<ProcId>,
    ui: &Ui,
    rows: &[VisibleRow],
    search_focused: bool,
    list_focused: bool,
    list_id: egui::Id,
) -> Keys {
    let none = Keys::default();
    if rows.is_empty() {
        return none;
    }
    let id_at = |i: usize| proc_id(&rows[i].node.row);
    // Tab from the search box moves into the list, on the first row.
    if search_focused && !list_focused {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Tab)) {
            ui.memory_mut(|m| m.request_focus(list_id));
            *sel = Selection::only(proc_id(&rows[0].node.row));
            return Keys { scroll_to: Some(0), ..none };
        }
        return none;
    }
    if !list_focused {
        return none;
    }
    let at = sel.cursor_index(rows.len(), id_at);
    if let Some((i, extend)) = keys::list_step(ui, at, rows.len()) {
        sel.moved(i, extend, rows.len(), id_at);
        return Keys { scroll_to: Some(i), ..none };
    }
    if keys::select_all(ui) {
        sel.all(rows.len(), id_at);
        return none;
    }
    let Some(i) = at else { return none };
    let r = &rows[i];
    let pid = r.node.row.pid;
    if keys::menu_key(ui.ctx()) {
        return Keys { menu: true, ..none };
    }
    if keys::copy_pressed(ui) {
        return Keys { action: Some(ProcessAction::Copy(CopyWhat::Name, pid)), ..none };
    }
    let pressed = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
    if pressed(Key::Delete) {
        return Keys { action: Some(ProcessAction::EndTask(pid, r.node.row.start_time)), ..none };
    }
    let shift = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, k));
    if r.has_children && shift(Key::ArrowRight) {
        return Keys { toggle: Some((super::branches(r.node), true)), ..none };
    }
    if r.has_children && shift(Key::ArrowLeft) {
        return Keys { toggle: Some((super::branches(r.node), false)), ..none };
    }
    if pressed(Key::ArrowRight) || pressed(Key::Enter) {
        if r.has_children && !r.expanded {
            return Keys { toggle: Some((vec![pid], true)), ..none };
        }
    } else if pressed(Key::ArrowLeft) {
        if r.has_children && r.expanded {
            return Keys { toggle: Some((vec![pid], false)), ..none };
        }
        // A child row: up to its parent, the nearest row above at a shallower depth.
        if let Some(j) = (0..i).rev().find(|&j| rows[j].depth < r.depth) {
            *sel = Selection::only(proc_id(&rows[j].node.row));
            return Keys { scroll_to: Some(j), ..none };
        }
    }
    none
}
