//! Undo/redo history shared by everything the user can rearrange (card boards, table columns).
//! Several histories can be on screen at once (the process list's columns sit on the Overview
//! board), so Ctrl+Z goes to the one holding the most recent edit, and Ctrl+Y (or Ctrl+Shift+Z) to
//! the one holding the most recently undone one, like a single app-wide history.

use egui::{Id, Key, Modifiers, Ui};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// Orders edits across all histories: higher is newer.
static SEQ: AtomicU64 = AtomicU64::new(1);

/// Steps kept per history.
const DEPTH: usize = 50;

pub struct History<T> {
    undo: Vec<(u64, T)>,
    redo: Vec<(u64, T)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new() }
    }
}

/// Each history's newest undo and redo step, and the frame it was last drawn on.
#[derive(Clone, Default)]
struct Tops(HashMap<Id, (u64, u64, u64)>);

impl<T> History<T> {
    /// Records the state from before an edit. Clears what was undone.
    pub fn push(&mut self, before: T) {
        self.undo.push((SEQ.fetch_add(1, Ordering::Relaxed), before));
        if self.undo.len() > DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Call once a frame while the history's owner is on screen. On Ctrl+Z / Ctrl+Y, if this
    /// history holds the newest step, swaps `now` for the state to restore and returns it. Not
    /// while a text box has the keyboard, where those keys undo typing instead.
    pub fn shortcuts(&mut self, ui: &Ui, id: Id, now: impl FnOnce() -> T) -> Option<T> {
        let ctx = ui.ctx();
        let frame = ctx.cumulative_frame_nr();
        let key = Id::unique("undo-history-tops");
        let mut tops: Tops = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
        // Only histories drawn this frame or the last one compete (others are on hidden pages).
        tops.0.retain(|_, (_, _, f)| *f + 1 >= frame);
        let mine = (self.undo.last().map_or(0, |s| s.0), self.redo.last().map_or(0, |s| s.0));
        let newest = |pick: fn(&(u64, u64, u64)) -> u64| {
            tops.0.iter().filter(|(k, _)| **k != id).map(|(_, v)| pick(v)).max().unwrap_or(0)
        };
        let (u_max, r_max) = (newest(|v| v.0), newest(|v| v.1));

        let mut out = None;
        if !ctx.text_edit_focused() {
            // Shift first: plain Ctrl+Z would also match Ctrl+Shift+Z.
            let (redo, undo) = ui.input(|i| {
                let redo = i.modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) && i.key_pressed(Key::Z)
                    || i.modifiers.matches_exact(Modifiers::COMMAND) && i.key_pressed(Key::Y);
                (redo, !redo && i.modifiers.matches_exact(Modifiers::COMMAND) && i.key_pressed(Key::Z))
            });
            if undo && mine.0 > 0 && mine.0 > u_max {
                out = self.step(true, now());
            } else if redo && mine.1 > 0 && mine.1 > r_max {
                out = self.step(false, now());
            }
            if out.is_some() {
                // Taken, so no other history acts on the same press this frame.
                ui.input_mut(|i| {
                    for k in [Key::Z, Key::Y] {
                        i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, k);
                        i.consume_key(Modifiers::COMMAND, k);
                    }
                });
            }
        }
        let mine = (self.undo.last().map_or(0, |s| s.0), self.redo.last().map_or(0, |s| s.0));
        tops.0.insert(id, (mine.0, mine.1, frame));
        ctx.data_mut(|d| d.insert_temp(key, tops));
        out
    }

    /// One undo (or redo) step: `now` moves to the other stack, keeping the step's place in time.
    pub fn step(&mut self, undo: bool, now: T) -> Option<T> {
        let (from, to) = if undo { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let (seq, t) = from.pop()?;
        to.push((seq, now));
        Some(t)
    }

    #[cfg(test)]
    pub fn lens(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}
