//! Access keys, as in Office and classic Windows: tap Alt (or hold it) and every control you can
//! reach shows a small key badge; press the key to click it, focus it or open it. Alt+<key> works
//! straight away too. Controls register here each frame from the shared widgets (buttons,
//! choices, search, tables, sidebar, dialogs, menus), so pages get it without extra code.
use crate::theme::Palette;
use egui::{Context, Event, Id, Key, LayerId, Order, Rect, Response, Ui};
use std::collections::HashMap;

#[derive(Clone)]
struct Entry {
    id: Id,
    rect: Rect,
    layer: LayerId,
    label: String,
    /// Assigned after lower ranks: the sidebar (1) goes after the page's own controls (0), so a
    /// page's "Search" gets S before the sidebar's "Services" does.
    rank: u8,
    /// Text fields and lists take focus; everything else is clicked.
    focus_only: bool,
}

#[derive(Clone, Default)]
struct State {
    /// Registered so far this frame.
    frame: Vec<Entry>,
    /// Last frame's reachable controls and their keys: what a key press now acts on.
    shown: Vec<(Entry, char)>,
    /// Badges stay up after an Alt tap until used, Esc, a click, or another Alt tap.
    toggled: bool,
    alt_down: bool,
    /// Alt went down and nothing else was pressed since: releasing it is a tap.
    alt_clean: bool,
    /// When Alt went down: only a quick release is a tap. Windows keeps keys it uses itself, so
    /// Alt+Tab, then Esc to cancel the switcher, reached us as "Alt down … Alt up" with nothing
    /// between, and latched the badges on.
    alt_since: Option<std::time::Instant>,
    /// The window was in the background. Coming back with Alt still held (Esc in the Alt+Tab
    /// switcher returns focus before Alt is let go) must not look like a fresh Alt press, or
    /// letting go of it reads as a tap and the badges stay up.
    blurred: bool,
}

/// Longest Alt press that still counts as a tap.
const TAP: std::time::Duration = std::time::Duration::from_millis(500);

fn slot() -> Id {
    Id::unique("access-keys")
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut State) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<State>(slot())))
}

fn push(ui: &Ui, id: Id, rect: Rect, label: &str, rank: u8, focus_only: bool) {
    let rect = rect.intersect(ui.clip_rect());
    if !rect.is_positive() || !ui.is_visible() || label.trim().is_empty() {
        return;
    }
    let e = Entry { id, rect, layer: ui.layer_id(), label: label.to_owned(), rank, focus_only };
    with(ui.ctx(), |s| s.frame.push(e));
}

/// Makes a clickable control reachable by its access key (`label`: what it says).
pub fn click(ui: &Ui, resp: &Response, label: &str) {
    if resp.enabled() {
        push(ui, resp.id, resp.rect, label, 0, false);
    }
}

/// The same for a sidebar entry, which gets its key after the page's controls.
pub fn nav(ui: &Ui, resp: &Response, label: &str) {
    push(ui, resp.id, resp.rect, label, 1, false);
}

/// A text field or list: its key gives it focus.
pub fn focus(ui: &Ui, rect: Rect, id: Id, label: &str) {
    push(ui, id, rect, label, 0, true);
}

/// `ui.button(text)` that can be reached with its access key.
pub fn button(ui: &mut Ui, text: &str) -> Response {
    let r = ui.button(text);
    click(ui, &r, text);
    r
}

/// `ui.checkbox` that can be reached with its access key.
pub fn checkbox(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let r = ui.checkbox(on, text);
    click(ui, &r, text);
    r
}

/// Adds any widget and makes it reachable under `label`.
pub fn add(ui: &mut Ui, widget: impl egui::Widget, label: &str) -> Response {
    let r = ui.add(widget);
    click(ui, &r, label);
    r
}

/// `ui.add_enabled`, reachable under `label` while enabled.
pub fn add_enabled(ui: &mut Ui, enabled: bool, widget: impl egui::Widget, label: &str) -> Response {
    let r = ui.add_enabled(enabled, widget);
    click(ui, &r, label);
    r
}

/// `ui.menu_button` whose button is reachable under its label (its items register themselves).
pub fn menu_button<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> Response {
    let r = ui.menu_button(label, add).response;
    click(ui, &r, label);
    r
}

/// The letter or digit a key types, for keys that can be access keys.
fn key_char(k: Key) -> Option<char> {
    let name = k.name();
    let mut c = name.chars();
    match (c.next(), c.next()) {
        (Some(ch), None) if ch.is_ascii_alphanumeric() => Some(ch.to_ascii_uppercase()),
        _ => None,
    }
}

/// Call first in the frame, before any widget: reads Alt and the keys against last frame's badges,
/// and turns a matched key into a click (or focus) the widget sees this frame.
pub fn begin(ctx: &Context) {
    let (events, alt, pressed, focused) = ctx
        .input(|i| (i.events.clone(), i.modifiers.alt, i.pointer.any_pressed(), i.viewport().focused.unwrap_or(true)));
    // The window in the background (Alt+Tab away, another app clicked): no badges, no half-seen tap.
    if !focused {
        with(ctx, |s| {
            s.toggled = false;
            s.alt_down = false;
            s.alt_since = None;
            s.blurred = true;
        });
        return;
    }
    with(ctx, |s| {
        if std::mem::take(&mut s.blurred) && alt {
            // Back with Alt already down: this press began elsewhere, so it can't be a tap.
            s.alt_down = true;
            s.alt_clean = false;
        }
    });
    let mut hit: Option<(Entry, Key, char)> = None;
    let mut hide = false;
    let mut eat_escape = false;
    with(ctx, |s| {
        s.frame.clear();
        let mut other_key = pressed;
        for e in &events {
            let Event::Key { key, pressed: true, modifiers, .. } = e else { continue };
            other_key = true;
            // Ctrl shortcuts (Ctrl+F, Ctrl+Tab) are never access keys.
            if modifiers.command {
                continue;
            }
            if s.toggled && *key == Key::Escape {
                hide = true;
                eat_escape = true;
                continue;
            }
            let wanted = s.toggled || (modifiers.alt && !modifiers.shift);
            if !wanted {
                continue;
            }
            match key_char(*key).and_then(|c| s.shown.iter().find(|(_, k)| *k == c).map(|(en, _)| (en.clone(), c))) {
                Some((en, c)) if hit.is_none() => hit = Some((en, *key, c)),
                // A key that matches nothing puts the badges away (Alt+← and the like pass on).
                _ if s.toggled => hide = true,
                _ => {}
            }
        }
        if alt && !s.alt_down {
            s.alt_clean = !other_key;
            s.alt_since = Some(std::time::Instant::now());
        } else if alt && other_key {
            s.alt_clean = false;
        }
        let quick = s.alt_since.is_some_and(|t| t.elapsed() <= TAP);
        if !alt && s.alt_down && s.alt_clean && quick {
            s.toggled = !s.toggled;
        }
        if !alt {
            s.alt_since = None;
        }
        s.alt_down = alt;
        if hide || pressed || hit.is_some() {
            s.toggled = false;
        }
    });
    if eat_escape {
        ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    }
    let Some((en, key, c)) = hit else { return };
    let lower = c.to_ascii_lowercase().to_string();
    let upper = c.to_string();
    ctx.input_mut(|i| {
        // The key and the letter it would type are both used up, so a focused field doesn't get it.
        i.events.retain(|e| match e {
            Event::Key { key: k, .. } => *k != key,
            Event::Text(t) => *t != lower && *t != upper,
            _ => true,
        });
        if !en.focus_only {
            i.events.push(Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_node: en.id.accesskit_id(),
                target_tree: egui::accesskit::TreeId::ROOT,
                data: None,
            }));
        }
    });
    ctx.memory_mut(|m| m.request_focus(en.id));
    ctx.request_repaint();
}

/// Keys for `entries` (id, label, sidebar?), in priority order, each different. The sidebar is a
/// long list read top to bottom, so it's numbered: 0, 1, 2… in the order shown (whatever pages this
/// system has), continuing with letters after 9. Everything else gets a letter from its label
/// ("Search" → S): the first free letter of a word, then any other letter of it, then any free
/// letter. A lettered control keeps last frame's letter while it's free, so badges don't jump when a
/// list grows. None when all 36 keys are used.
fn assign(entries: &[(Id, &str, bool)], prev: &HashMap<Id, char>) -> Vec<Option<char>> {
    let mut taken = std::collections::HashSet::new();
    let mut out = vec![None; entries.len()];
    let mut digits = '0'..='9';
    for (i, _) in entries.iter().enumerate().filter(|(_, e)| e.2) {
        match digits.next() {
            Some(d) => {
                taken.insert(d);
                out[i] = Some(d);
            }
            None => break,
        }
    }
    for (i, (id, _, _)) in entries.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        if let Some(&c) = prev.get(id).filter(|c| c.is_ascii_alphabetic()) {
            if taken.insert(c) {
                out[i] = Some(c);
            }
        }
    }
    let spare: Vec<char> = ('A'..='Z').collect();
    for (i, (_, label, _)) in entries.iter().enumerate() {
        if out[i].is_some() {
            continue;
        }
        let words = label.split_whitespace().filter_map(|w| w.chars().next());
        let rest = label.chars();
        let pick = words
            .chain(rest)
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| c.to_ascii_uppercase())
            .chain(spare.iter().copied())
            .find(|c| !taken.contains(c));
        if let Some(c) = pick {
            taken.insert(c);
            out[i] = Some(c);
        }
    }
    out
}

/// Call last in the frame: works out this frame's keys (only what can be reached now: a dialog's
/// controls while one is open, an open menu's items while a menu is open) and draws the badges
/// while they're showing.
pub fn end(ctx: &Context, p: Palette) {
    let modal = ctx.memory(|m| m.top_modal_layer());
    let popup = ctx.any_popup_open();
    let (shown, show) = with(ctx, |s| {
        let mut list: Vec<Entry> = std::mem::take(&mut s.frame)
            .into_iter()
            .filter(|e| match modal {
                Some(m) => e.layer == m,
                None if popup => e.layer.order == Order::Foreground,
                None => e.layer.order != Order::Foreground,
            })
            .collect();
        // Rank, then the order they were drawn (stable: the same layout draws in the same order).
        list.sort_by_key(|e| e.rank);
        let prev: HashMap<Id, char> = s.shown.iter().map(|(e, c)| (e.id, *c)).collect();
        let keys = assign(&list.iter().map(|e| (e.id, e.label.as_str(), e.rank == 1)).collect::<Vec<_>>(), &prev);
        s.shown = list.into_iter().zip(keys).filter_map(|(e, k)| Some((e, k?))).collect();
        (s.shown.clone(), s.toggled || s.alt_down)
    });
    if !show {
        return;
    }
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("access-badges")));
    let font = egui::FontId::monospace(11.0);
    let ink = crate::theme::text_on(p.accent);
    for (e, c) in shown {
        let g = painter.layout_no_wrap(c.to_string(), font.clone(), ink);
        let size = egui::vec2((g.size().x + 8.0).max(16.0), 16.0);
        // Over the control's top-left corner, nudged out a little so the label stays readable.
        let mut r = Rect::from_min_size(e.rect.left_top() - egui::vec2(4.0, 4.0), size);
        // Controls at the window's edge (the sidebar) keep their badge inside the window.
        let screen = ctx.content_rect();
        r = r.translate(egui::vec2((screen.left() - r.left()).max(0.0), (screen.top() - r.top()).max(0.0)));
        painter.rect_filled(r, 4.0, p.accent);
        painter.galley(r.center() - g.size() / 2.0, g, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two controls starting with the same letter ("Start" and "Stop" in a service's menu) must not
    // both get S, and a new control appearing above an existing one (a list that grew) must not
    // take the key the existing one already showed.
    #[test]
    fn keys_unique_and_stable() {
        let (a, b, c) = (Id::unique("start"), Id::unique("stop"), Id::unique("search"));
        let first = assign(&[(a, "Start", false), (b, "Stop", false)], &HashMap::new());
        assert_eq!(first, vec![Some('S'), Some('T')]);
        let prev = HashMap::from([(a, 'S'), (b, 'T')]);
        let next = assign(&[(c, "Search", false), (a, "Start", false), (b, "Stop", false)], &prev);
        assert_eq!(next[1..], [Some('S'), Some('T')]);
        assert!(next[0].is_some() && next[0] != Some('S') && next[0] != Some('T'));
    }

    // A sidebar longer than ten entries (23 on a laptop with two GPUs and two disks) runs out of
    // digits: the rest must get letters the page's own controls aren't using, never a repeat.
    #[test]
    fn long_sidebar_continues_with_free_letters() {
        let ids: Vec<Id> = (0..14).map(|i| Id::unique(("nav", i))).collect();
        let search = Id::unique("search");
        let mut entries = vec![(search, "Search", false)];
        entries.extend(ids.iter().map(|&id| (id, "Services", true)));
        let keys = assign(&entries, &HashMap::new());
        assert_eq!(keys[0], Some('S'));
        let digits: Vec<char> = keys[1..11].iter().map(|k| k.unwrap()).collect();
        assert_eq!(digits, ('0'..='9').collect::<Vec<_>>());
        let rest: Vec<char> = keys[11..].iter().map(|k| k.unwrap()).collect();
        assert!(rest.iter().all(|c| c.is_ascii_alphabetic() && *c != 'S'));
        let mut all: Vec<char> = keys.iter().flatten().copied().collect();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), keys.len());
    }
}
