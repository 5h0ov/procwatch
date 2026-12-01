//! A board of movable, resizable tiles, used by the Overview and every hardware page.
//! A tile is dragged from anywhere on it (a drag starts after the pointer moves a few pixels, so
//! clicks never move anything) onto another tile, and the two swap places; tiles are resized by
//! the gaps between them and never stacked into hidden tabs. Ctrl+Z / Ctrl+Y undo and redo swaps
//! and resizes. The layout is saved per board and restored on the next launch.
//!
//! egui_tiles' own drag and drop is off: it splits whatever region is under the pointer and
//! inserts the tile there, so where a card lands was hard to predict. A swap only trades two
//! panes, so the layout's rows, columns and sizes stay exactly as they were.
use crate::theme::Palette;
use crate::widgets::card::real_drag;
use egui::{Pos2, Rect, RichText, Sense, Ui};
use egui_tiles::{Behavior, Container, Linear, LinearDir, SimplificationOptions, Tile, TileId, Tree, UiResponse};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::time::{Duration, Instant};

const SAVE_DELAY: Duration = Duration::from_secs(1);
const TITLE_H: f32 = 26.0;

/// How a pane is drawn: inside the board's titled frame, or raw (the pane draws its own frame
/// and reports drags itself, like the Overview cards).
pub enum Frame {
    Titled(String),
    Raw,
}

pub struct Board<P> {
    tree: Tree<P>,
    changed_at: Option<Instant>,
    /// Layouts before each move or resize, for Ctrl+Z; and the ones undone, for Ctrl+Y.
    undo: Vec<Tree<P>>,
    redo: Vec<Tree<P>>,
    /// The layout as it was when the current drag started (one gesture = one undo step).
    before_gesture: Option<Tree<P>>,
    /// The layout after the last finished gesture.
    settled: Tree<P>,
    /// The card being dragged and where the pointer grabbed it.
    dragging: Option<(TileId, Pos2)>,
    /// Esc cancelled a drag: don't start another until the button is released.
    cancelled: bool,
    /// Focus was lost mid-drag: the held button egui remembers is stale until a real press.
    stale: bool,
    /// The drop target last highlighted (kept while it fades out), and where the gliding
    /// highlight was drawn; both cleared when a drag ends.
    highlight: Option<Rect>,
    highlight_shown: Option<Rect>,
}

/// How long the drop highlight takes to glide to a new target or fade (seconds).
const ANIM: f32 = 0.12;

/// Undo steps kept per board.
const UNDO_DEPTH: usize = 50;

impl<P: Clone + PartialEq + Serialize + DeserializeOwned> Board<P> {
    /// Loads a saved layout, or `default()` if there is none, it can't be read, or `valid` rejects it.
    pub fn load(json: Option<&str>, default: impl FnOnce() -> Tree<P>, valid: impl Fn(&Tree<P>) -> bool) -> Self {
        let tree = json
            .and_then(|j| serde_json::from_str::<Tree<P>>(j).ok())
            .filter(|t| t.root.is_some() && valid(t))
            .map(|mut t| {
                untab(&mut t);
                t
            })
            .unwrap_or_else(default);
        Self {
            settled: tree.clone(),
            tree,
            changed_at: None,
            undo: Vec::new(),
            redo: Vec::new(),
            before_gesture: None,
            dragging: None,
            cancelled: false,
            stale: false,
            highlight: None,
            highlight_shown: None,
        }
    }

    /// Trades the panes of two tiles. The tiles (and so their slots' sizes) stay where they are;
    /// only what they show changes. One undo step. False if either isn't a pane.
    fn swap(&mut self, a: TileId, b: TileId) -> bool {
        let pane = |id| match self.tree.tiles.get(id) {
            Some(Tile::Pane(p)) => Some(p.clone()),
            _ => None,
        };
        let (Some(pa), Some(pb)) = (pane(a), pane(b)) else { return false };
        if a == b {
            return false;
        }
        self.push_undo(self.tree.clone());
        self.tree.tiles.insert(a, Tile::Pane(pb));
        self.tree.tiles.insert(b, Tile::Pane(pa));
        self.settled = self.tree.clone();
        self.changed_at = Some(Instant::now());
        true
    }

    /// Moves a pane into `container` at `index` (`None`: a new row above (0) or below (1) the
    /// whole board). The card takes an equal share of its new row; the row it left keeps its
    /// other cards' shares (they're relative, so the rest simply grow into the space), and a row
    /// left empty or with one card is folded away. One undo step.
    fn insert(&mut self, moved: TileId, container: Option<TileId>, index: usize) {
        let before = self.tree.clone();
        let dest = match container {
            Some(c) => c,
            None => {
                let Some(root) = self.tree.root.filter(|r| *r != moved) else { return };
                let v =
                    self.tree.tiles.insert_container(Container::Linear(Linear::new(LinearDir::Vertical, vec![root])));
                self.tree.root = Some(v);
                v
            }
        };
        self.tree.move_tile_to_container(moved, dest, index, false);
        if let Some(Tile::Container(Container::Linear(l))) = self.tree.tiles.get_mut(dest) {
            let others: Vec<f32> = l.children.iter().filter(|c| **c != moved).map(|c| l.shares[*c]).collect();
            let share = if others.is_empty() { 1.0 } else { others.iter().sum::<f32>() / others.len() as f32 };
            l.shares.set_share(moved, share.max(0.01));
        }
        self.tree.simplify(&simplification());
        if self.tree != before {
            self.push_undo(before);
            self.settled = self.tree.clone();
            self.changed_at = Some(Instant::now());
        }
    }

    /// Insert bars: in the gaps between a row's (or column's) cards and at both ends, and above
    /// and below the whole board when it's a single row. Bars that would leave the card where it
    /// is are left out.
    fn bars(&self, from: TileId) -> Vec<(Option<TileId>, usize, Rect)> {
        let tiles = &self.tree.tiles;
        let home = tiles.parent_of(from).and_then(|par| match tiles.get(par) {
            Some(Tile::Container(c)) => c.children().position(|c| *c == from).map(|i| (par, i)),
            _ => None,
        });
        let mut out = Vec::new();
        for (id, t) in tiles.iter() {
            let Tile::Container(Container::Linear(l)) = t else { continue };
            let Some(r) = tiles.rect(*id) else { continue };
            let kids: Vec<(usize, Rect)> =
                l.children.iter().enumerate().filter_map(|(i, c)| tiles.rect(*c).map(|r| (i, r))).collect();
            let across = l.dir == LinearDir::Horizontal;
            let span = |r: Rect| if across { (r.left(), r.right()) } else { (r.top(), r.bottom()) };
            for k in 0..=kids.len() {
                if kids.is_empty() {
                    break;
                }
                let index = if k < kids.len() { kids[k].0 } else { kids[k - 1].0 + 1 };
                if home.is_some_and(|(par, i)| par == *id && (index == i || index == i + 1)) {
                    continue;
                }
                let at = if k == 0 {
                    span(kids[0].1).0 + BAR_W / 2.0
                } else if k == kids.len() {
                    span(kids[k - 1].1).1 - BAR_W / 2.0
                } else {
                    (span(kids[k - 1].1).1 + span(kids[k].1).0) / 2.0
                };
                out.push((Some(*id), index, bar_rect(across, at, r)));
            }
        }
        // A board of one row (egui_tiles folds a single-row column away) still gets "new row" bars.
        if let Some(root) = self.tree.root.filter(|r| *r != from) {
            let column =
                matches!(tiles.get(root), Some(Tile::Container(Container::Linear(l))) if l.dir == LinearDir::Vertical);
            if let (false, Some(r)) = (column, tiles.rect(root)) {
                out.push((None, 0, bar_rect(false, r.top() + BAR_W / 2.0, r)));
                out.push((None, 1, bar_rect(false, r.bottom() - BAR_W / 2.0, r)));
            }
        }
        out
    }

    /// Where a release at `at` would put the card: near a gap (an insert bar) inserts, over
    /// another card's body swaps; never both.
    fn drop_at(&self, from: TileId, at: Pos2, bars: &[(Option<TileId>, usize, Rect)]) -> Option<Drop> {
        let near = bars
            .iter()
            .map(|b| (b, b.2.distance_to_pos(at)))
            .filter(|(_, d)| *d <= BAR_REACH)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((&(container, index, bar), _)) = near {
            return Some(Drop::Insert { container, index, bar });
        }
        self.tree.tiles.iter().find_map(|(id, t)| match t {
            Tile::Pane(_) if *id != from => {
                self.tree.tiles.rect(*id).filter(|r| r.contains(at)).map(|r| Drop::Swap(*id, r))
            }
            _ => None,
        })
    }

    /// Follows a card drag started by a pane this frame or earlier: shows the insert bars, the
    /// card or bar under the pointer, and a ghost of the dragged card; applies the drop on
    /// release. Esc cancels.
    fn drag(&mut self, ui: &Ui, p: Palette, started: Option<TileId>, frame: &dyn Fn(&P) -> Frame) {
        let (down, pos, origin, esc, pressed) = ui.input(|i| {
            (
                i.pointer.any_down(),
                i.pointer.latest_pos(),
                i.pointer.press_origin(),
                i.key_pressed(egui::Key::Escape),
                i.pointer.any_pressed(),
            )
        });
        if !down {
            self.cancelled = false;
        }
        // After focus came back, the button egui still thinks is held is stale (its release went
        // to the other window): moving the mouse would otherwise restart the old drag. Wait for a
        // real press.
        if pressed || !down {
            self.stale = false;
        }
        if self.dragging.is_none() && !self.cancelled && !self.stale {
            if let (Some(id), Some(o)) = (started, origin) {
                self.dragging = Some((id, o));
                self.highlight = None;
                self.highlight_shown = None;
            }
        }
        let Some((from, grab)) = self.dragging else { return };
        // The window lost focus mid-drag (Win+Shift+S, Alt+Tab, a notification): the button's
        // release goes to the other window, so the drag would hang with its bars and outline on
        // screen. Cancel it, as Esc does.
        let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
        let Some(pos) = pos.filter(|_| focused) else {
            self.dragging = None;
            // Nothing left on screen (the highlight would otherwise stay lit on the last target),
            // and no waiting for a release: it went to the other window and never comes here, so
            // the next press must start a fresh drag.
            self.highlight = None;
            self.highlight_shown = None;
            self.cancelled = false;
            self.stale = true;
            ui.ctx().request_repaint();
            return;
        };
        if esc {
            self.dragging = None;
            self.cancelled = down;
            return;
        }
        let bars = self.bars(from);
        let target = self.drop_at(from, pos, &bars);
        if !down {
            self.dragging = None;
            match target {
                Some(Drop::Swap(to, _)) => {
                    self.swap(from, to);
                }
                Some(Drop::Insert { container, index, .. }) => self.insert(from, container, index),
                None => {}
            }
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        // Above the cards, so neither the highlight nor the ghost hides under a pane's content.
        let painter =
            ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with("board-drag")));
        if let Some(src) = self.tree.tiles.rect(from) {
            // The card's own "held" highlight would read as a second drop target: veil it instead.
            painter.rect_filled(src, 6.0, p.bg.gamma_multiply(0.6));
            for (_, _, bar) in &bars {
                painter.rect_filled(*bar, 2.0, p.accent.gamma_multiply(0.3));
            }
            // The highlight glides from one target to the next and fades in and out, like
            // egui_tiles' old drop preview: the same accent fill and outline. A card gets the
            // faint fill; a bar is filled solid. egui's animations repaint only while they move.
            let (want, solid) = match target {
                Some(Drop::Swap(_, r)) => (Some(r.shrink(2.0)), 0.0),
                Some(Drop::Insert { bar, .. }) => (Some(bar.expand(1.0)), 1.0),
                None => (None, 0.0),
            };
            if want.is_some() {
                self.highlight = want;
            }
            let ctx = ui.ctx();
            let id = ui.scope_id().with("board-drop");
            let alpha = ctx.animate_bool_with_time(id, want.is_some(), ANIM);
            if let (Some(r), true) = (self.highlight, alpha > 0.0) {
                // The first target of a drag appears in place instead of flying in from the last drag's.
                let fresh = self.highlight_shown.is_none();
                let glide = |k: &str, v: f32| {
                    if fresh {
                        ctx.animate_value_with_time(id.with(k), v, 0.0)
                    } else {
                        ctx.animate_value_with_time(id.with(k), v, ANIM)
                    }
                };
                let r = Rect::from_min_max(
                    egui::pos2(glide("l", r.left()), glide("t", r.top())),
                    egui::pos2(glide("r", r.right()), glide("b", r.bottom())),
                );
                let solid = glide("solid", solid);
                let fill = p.accent.gamma_multiply((0.18 + 0.82 * solid) * alpha);
                painter.rect(
                    r,
                    6.0 - 4.0 * solid,
                    fill,
                    egui::Stroke::new(1.5, p.accent.gamma_multiply(alpha)),
                    egui::StrokeKind::Inside,
                );
                self.highlight_shown = Some(r);
            }
            // A small copy of the card under the pointer, held where it was grabbed.
            let scale = (240.0 / src.width()).min(150.0 / src.height()).min(1.0);
            let ghost = Rect::from_min_size(pos - (grab - src.min) * scale, src.size() * scale);
            painter.rect(
                ghost,
                6.0,
                p.card.gamma_multiply(0.85),
                egui::Stroke::new(1.5, p.accent.gamma_multiply(0.8)),
                egui::StrokeKind::Inside,
            );
            let title = match self.tree.tiles.get(from) {
                Some(Tile::Pane(pane)) => match frame(pane) {
                    Frame::Titled(t) => t,
                    Frame::Raw => String::new(),
                },
                _ => String::new(),
            };
            painter.text(
                ghost.left_top() + egui::vec2(10.0, 8.0),
                egui::Align2::LEFT_TOP,
                title,
                egui::FontId::proportional(12.5),
                p.text,
            );
        }
    }

    /// Adds cards that a saved layout doesn't have yet (a reading this PC gained since, like fans
    /// once procwatch runs as administrator), at the end of the top-level row or column, so the
    /// user's arrangement stays as it was.
    pub fn add_missing(&mut self, panes: &[P], first_row: bool)
    where
        P: PartialEq + Clone,
    {
        let have: Vec<P> = self
            .tree
            .tiles
            .iter()
            .filter_map(|(_, t)| match t {
                egui_tiles::Tile::Pane(p) => Some(p.clone()),
                _ => None,
            })
            .collect();
        let Some(root) = self.tree.root else { return };
        let missing: Vec<&P> = panes.iter().filter(|p| !have.contains(p)).collect();
        if missing.is_empty() {
            return;
        }
        // Into the first or last row when the board is rows of cards (most are), else beside the
        // rest. A small card (a fan dial) sits best up top beside the facts.
        let target = match self.tree.tiles.get(root) {
            Some(egui_tiles::Tile::Container(c)) => {
                let mut kids = c.children();
                if first_row {
                    kids.next()
                } else {
                    kids.last()
                }
            }
            .copied()
            .filter(|&last| matches!(self.tree.tiles.get(last), Some(egui_tiles::Tile::Container(_))))
            .unwrap_or(root),
            _ => root,
        };
        for p in missing {
            let id = self.tree.tiles.insert_pane(p.clone());
            if let Some(egui_tiles::Tile::Container(c)) = self.tree.tiles.get_mut(target) {
                c.add_child(id);
            }
        }
        // Not the user's edit: no undo step for it.
        self.settled = self.tree.clone();
    }

    /// "Reset layout" can be undone too.
    pub fn reset(&mut self, default: Tree<P>) {
        self.push_undo(self.tree.clone());
        self.tree = default;
        self.settled = self.tree.clone();
        self.changed_at = None;
    }

    /// Turns this frame's layout change (if any) into undo history: everything from press to
    /// release is one step. `released`: a mouse button went up this frame.
    fn track(&mut self, edited: bool, pressed: bool, released: bool) {
        // A dropped card lands on the frame the button is released, so that frame counts as the
        // user's too (or moves would never become undo steps).
        let by_user = pressed || released;
        if edited && self.before_gesture.is_none() {
            if by_user {
                // The first change of a drag or resize: remember the layout from before it.
                self.before_gesture = Some(self.settled.clone());
            } else {
                // Not the user's doing (the board tidying itself): the new baseline, not a step.
                self.settled = self.tree.clone();
            }
        }
        if self.before_gesture.is_some() && !pressed {
            let before = self.before_gesture.take().expect("checked");
            self.push_undo(before);
            self.settled = self.tree.clone();
        }
    }

    fn push_undo(&mut self, t: Tree<P>) {
        self.undo.push(t);
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    /// Ctrl+Z undoes the last move or resize; Ctrl+Y (or Ctrl+Shift+Z) redoes it. Not while a text
    /// box has the keyboard, where those keys undo typing instead.
    fn shortcuts(&mut self, ui: &Ui) {
        use egui::{Key, Modifiers};
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        // Shift first: plain Ctrl+Z would also match Ctrl+Shift+Z.
        let redo = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::COMMAND, Key::Y)
        });
        let undo = !redo && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        if undo || redo {
            self.step(undo);
        }
    }

    /// One undo (or redo) step, if there is one.
    fn step(&mut self, undo: bool) {
        let t = if undo { self.undo.pop() } else { self.redo.pop() };
        if let Some(t) = t {
            let now = std::mem::replace(&mut self.tree, t);
            if undo {
                self.redo.push(now)
            } else {
                self.undo.push(now)
            }
            self.settled = self.tree.clone();
            self.changed_at = Some(Instant::now());
        }
    }

    pub fn json(&self) -> Option<String> {
        serde_json::to_string(&self.tree).ok()
    }

    #[cfg(test)]
    pub fn tree(&self) -> &Tree<P> {
        &self.tree
    }

    /// Draws the board. `frame` picks each pane's frame; `content` draws it and returns true when a
    /// raw pane is being dragged. Returns true once a layout change has settled and should be saved.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        p: Palette,
        frame: &dyn Fn(&P) -> Frame,
        content: &mut dyn FnMut(&mut Ui, &mut P) -> bool,
    ) -> bool {
        self.shortcuts(ui);
        let mut b = BoardBehavior { p, frame, content, edited: false, drag_started: None };
        self.tree.ui(&mut b, ui);
        let (edited, started) = (b.edited | untab(&mut self.tree), b.drag_started);
        self.drag(ui, p, started, frame);
        let (pressed, released) = ui.ctx().input(|i| (i.pointer.any_down(), i.pointer.any_released()));
        if edited {
            self.changed_at = Some(Instant::now());
        }
        self.track(edited, pressed, released);
        match self.changed_at {
            Some(t) if t.elapsed() >= SAVE_DELAY && !ui.ctx().input(|i| i.pointer.any_down()) => {
                self.changed_at = None;
                true
            }
            Some(_) => {
                ui.ctx().request_repaint_after(SAVE_DELAY);
                false
            }
            None => false,
        }
    }
}

/// Dropping a tile onto the middle of another makes egui_tiles create tabs, which hide all but one
/// tile. Boards never show tabs: any tab group becomes a side-by-side row. Returns true if changed.
pub fn untab<P>(t: &mut Tree<P>) -> bool {
    let ids: Vec<TileId> = t
        .tiles
        .iter()
        .filter(|(_, tile)| matches!(tile, Tile::Container(Container::Tabs(_))))
        .map(|(id, _)| *id)
        .collect();
    for id in &ids {
        if let Some(Tile::Container(c)) = t.tiles.get_mut(*id) {
            let children: Vec<TileId> = c.children().copied().collect();
            *c = Container::Linear(Linear::new(LinearDir::Horizontal, children));
        }
    }
    !ids.is_empty()
}

/// Where a dragged card would land.
#[derive(Clone, Copy)]
enum Drop {
    /// Onto another card: the two swap.
    Swap(TileId, Rect),
    /// Onto an insert bar: into `container` (`None`: a new row above or below the board) at `index`.
    Insert { container: Option<TileId>, index: usize, bar: Rect },
}

/// Insert bars' thickness, and how near (px) the pointer must be for one to win over a swap.
const BAR_W: f32 = 4.0;
const BAR_REACH: f32 = 12.0;

/// A bar at `at` across `r`: upright between side-by-side cards (`across`), else lying flat.
fn bar_rect(across: bool, at: f32, r: Rect) -> Rect {
    let h = BAR_W / 2.0;
    if across {
        Rect::from_min_max(egui::pos2(at - h, r.top()), egui::pos2(at + h, r.bottom()))
    } else {
        Rect::from_min_max(egui::pos2(r.left(), at - h), egui::pos2(r.right(), at + h))
    }
}

fn simplification() -> SimplificationOptions {
    SimplificationOptions { all_panes_must_have_tabs: false, ..Default::default() }
}

pub fn contains<P>(t: &Tree<P>, f: impl Fn(&P) -> bool) -> bool {
    t.tiles.iter().any(|(_, tile)| matches!(tile, Tile::Pane(x) if f(x)))
}

struct BoardBehavior<'a, P> {
    p: Palette,
    frame: &'a dyn Fn(&P) -> Frame,
    content: &'a mut dyn FnMut(&mut Ui, &mut P) -> bool,
    edited: bool,
    /// A pane being dragged this frame; the board turns it into a swap.
    drag_started: Option<TileId>,
}

impl<P> Behavior<P> for BoardBehavior<'_, P> {
    // Never returns `DragStarted`: that would hand the drag to egui_tiles' split-and-insert drop.
    fn pane_ui(&mut self, ui: &mut Ui, id: TileId, pane: &mut P) -> UiResponse {
        match (self.frame)(pane) {
            Frame::Raw => {
                if (self.content)(ui, pane) {
                    self.drag_started.get_or_insert(id);
                }
            }
            Frame::Titled(title) => {
                let p = self.p;
                let rect = ui.max_rect();
                ui.painter().rect(rect, 6.0, p.card, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                // Untitled panes (their content speaks for itself) keep a slim strip to drag by.
                let bar_h = if title.is_empty() { 12.0 } else { TITLE_H };
                let bar = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), bar_h));
                // The whole card is a handle, not just the title strip. Registered before the
                // content, so buttons, headers and charts inside still get their own clicks; any
                // empty spot drags the card (after a few pixels, so a click never moves it).
                let drag = ui.interact(rect, ui.scope_id().with("pane-drag"), Sense::drag());
                if ui.rect_contains_pointer(bar) {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                ui.painter().text(
                    bar.left_center() + egui::vec2(12.0, 1.0),
                    egui::Align2::LEFT_CENTER,
                    title,
                    egui::FontId::proportional(12.5),
                    p.muted,
                );
                let body = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + 12.0, bar.bottom()),
                    rect.max - egui::vec2(12.0, 10.0),
                );
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(body));
                inner.set_clip_rect(body.intersect(ui.clip_rect()));
                // Content taller than its tile scrolls inside the tile instead of overflowing.
                egui::ScrollArea::vertical()
                    .id_salt(ui.scope_id().with("pane-scroll"))
                    .auto_shrink([false, false])
                    .show(&mut inner, |ui| {
                        (self.content)(ui, pane);
                    });
                crate::widgets::card::held(ui, rect, &drag, p);
                if real_drag(ui, &drag) {
                    self.drag_started.get_or_insert(id);
                }
            }
        }
        UiResponse::None
    }

    // Belt and braces: egui_tiles' own drag (by tab or pane) stays off; the board swaps instead.
    fn is_tile_draggable(&self, _tiles: &egui_tiles::Tiles<P>, _tile_id: TileId) -> bool {
        false
    }

    fn tab_title_for_pane(&mut self, pane: &P) -> egui::WidgetText {
        match (self.frame)(pane) {
            Frame::Titled(t) => RichText::new(t).into(),
            Frame::Raw => "".into(),
        }
    }

    fn simplification_options(&self) -> SimplificationOptions {
        simplification()
    }

    fn gap_width(&self, _style: &egui::Style) -> f32 {
        10.0
    }

    fn min_size(&self) -> f32 {
        56.0
    }

    fn resize_stroke(&self, _style: &egui::Style, state: egui_tiles::ResizeState) -> egui::Stroke {
        match state {
            egui_tiles::ResizeState::Idle => egui::Stroke::NONE,
            // Neutral, like the rest of the chrome; the accent colour is kept for data.
            _ => egui::Stroke::new(2.0, self.p.muted),
        }
    }

    fn on_edit(&mut self, _action: egui_tiles::EditAction) {
        self.edited = true;
    }
}

/// Rows of panes side by side: `(panes with relative widths, relative row height)`.
pub fn rows<P>(id: &str, rows: Vec<(Vec<(P, f32)>, f32)>) -> Tree<P> {
    let mut tiles = egui_tiles::Tiles::default();
    let mut row_ids = Vec::new();
    for (panes, height) in rows {
        let ids: Vec<(TileId, f32)> = panes.into_iter().map(|(pane, w)| (tiles.insert_pane(pane), w)).collect();
        let row = if ids.len() == 1 {
            ids[0].0
        } else {
            let mut lin = Linear::new(LinearDir::Horizontal, ids.iter().map(|x| x.0).collect());
            for (id, w) in &ids {
                lin.shares.set_share(*id, *w);
            }
            tiles.insert_container(Container::Linear(lin))
        };
        row_ids.push((row, height));
    }
    let mut root = Linear::new(LinearDir::Vertical, row_ids.iter().map(|x| x.0).collect());
    for (id, h) in &row_ids {
        root.shares.set_share(*id, *h);
    }
    let root = tiles.insert_container(Container::Linear(root));
    Tree::new(egui::Id::unique(id), root, tiles)
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    fn board() -> Board<u32> {
        Board::load(None, || rows("t", vec![(vec![(1, 1.0), (2, 1.0)], 1.0)]), |_| true)
    }

    /// Stand-in for a layout change made by the mouse (a resize, say), outside `Board::swap`.
    fn swap(b: &mut Board<u32>) {
        for (_, tile) in b.tree.tiles.iter_mut() {
            if let Tile::Container(Container::Linear(l)) = tile {
                if l.children.len() == 2 && l.dir == LinearDir::Horizontal {
                    l.children.swap(0, 1);
                }
            }
        }
    }

    // A dropped card lands on the frame the mouse button goes up, when nothing is held any more;
    // that change was being treated as the board tidying itself, so moves could never be undone.
    #[test]
    fn a_card_dropped_on_release_can_be_undone_and_redone() {
        let mut b = board();
        let original = b.tree.clone();
        swap(&mut b);
        b.track(true, false, true); // the drop: changed on the release frame
        let moved = b.tree.clone();
        assert_eq!(b.undo.len(), 1);
        b.step(true);
        assert_eq!(b.tree, original);
        b.step(false);
        assert_eq!(b.tree, moved);
    }

    // A change nobody made (no button held or released) must not become an undo step.
    #[test]
    fn changes_without_the_mouse_are_not_undo_steps() {
        let mut b = board();
        swap(&mut b);
        b.track(true, false, false);
        assert!(b.undo.is_empty());
    }

    // Moving tile ids between containers would carry each card's size with it and leave the
    // other row's shares pointing at a tile that left: a swap must keep every slot's size where
    // it was, and be a single undo step.
    #[test]
    fn swapping_across_rows_keeps_sizes_and_undoes_in_one_step() {
        let mut b = Board::load(
            None,
            || rows("t", vec![(vec![(1, 3.0), (2, 1.0)], 2.0), (vec![(3, 1.0), (4, 1.0)], 1.0)]),
            |_| true,
        );
        let original = b.tree.clone();
        let id = |b: &Board<u32>, want: u32| {
            b.tree.tiles.iter().find_map(|(id, t)| matches!(t, Tile::Pane(p) if *p == want).then_some(*id)).unwrap()
        };
        let (one, four) = (id(&b, 1), id(&b, 4));
        assert!(b.swap(one, four));
        assert_eq!(id(&b, 4), one);
        assert_eq!(id(&b, 1), four);
        // Same containers, same children, same shares: only the panes moved.
        for (tid, t) in original.tiles.iter() {
            if let Tile::Container(c) = t {
                assert_eq!(Some(&Tile::Container(c.clone())), b.tree.tiles.get(*tid));
            }
        }
        assert_eq!(b.undo.len(), 1);
        b.step(true);
        assert_eq!(b.tree, original);
        assert!(!b.swap(one, one), "dropping a card on itself does nothing");
    }

    // Moving the last cards out of a row must not leave an empty (zero-size) row behind, and the
    // moved card must not land with a zero or missing share (a card squeezed to nothing).
    #[test]
    fn inserting_the_last_cards_of_a_row_elsewhere_leaves_no_empty_row() {
        let mut b = Board::load(
            None,
            || rows("t", vec![(vec![(1, 1.0), (2, 1.0)], 1.0), (vec![(3, 2.0), (4, 1.0)], 1.0), (vec![(5, 1.0)], 1.0)]),
            |_| true,
        );
        let id = |b: &Board<u32>, want: u32| {
            b.tree.tiles.iter().find_map(|(id, t)| matches!(t, Tile::Pane(p) if *p == want).then_some(*id)).unwrap()
        };
        let row1 = b.tree.tiles.parent_of(id(&b, 1)).unwrap();
        let original = b.tree.clone();
        b.insert(id(&b, 3), Some(row1), 0);
        b.insert(id(&b, 4), Some(row1), 3);
        assert_eq!(b.undo.len(), 2);
        let root = b.tree.root.unwrap();
        for (_, t) in b.tree.tiles.iter() {
            if let Tile::Container(Container::Linear(l)) = t {
                assert!(!l.children.is_empty(), "empty row left behind");
                assert!(l.children.iter().all(|c| l.shares[*c] > 0.0));
            }
        }
        let Some(Tile::Container(Container::Linear(top))) = b.tree.tiles.get(root) else { panic!("root") };
        assert_eq!(top.children.len(), 2, "rows: [3 1 2 4] and [5]");
        let Some(Tile::Container(Container::Linear(r))) = b.tree.tiles.get(top.children[0]) else { panic!("row") };
        let order: Vec<u32> = r
            .children
            .iter()
            .map(|c| match b.tree.tiles.get(*c) {
                Some(Tile::Pane(p)) => *p,
                _ => 0,
            })
            .collect();
        assert_eq!(order, vec![3, 1, 2, 4]);
        b.step(true);
        b.step(true);
        assert_eq!(b.tree, original);
    }
}
