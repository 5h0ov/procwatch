//! Reorderable table columns: drag a header sideways and drop it where the accent line shows.
//! Each table's order is kept by name and saved with the layouts ("Reset layout" resets it too).
use crate::theme::Palette;
use egui::{Rect, Response, Ui};
use procwatch_core::sort::SortDir;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Saved orders by table, as indices into that table's own column list.
static ORDERS: Mutex<BTreeMap<String, Vec<usize>>> = Mutex::new(BTreeMap::new());
/// Widths the user dragged a column to, by table and column (not by position, so a width
/// follows its column when the order changes).
static WIDTHS: Mutex<BTreeMap<String, BTreeMap<usize, f32>>> = Mutex::new(BTreeMap::new());
const PREFIX: &str = "columns:";
const WIDTH_PREFIX: &str = "widths:";

/// Loads saved orders and widths from the settings' layouts (at startup).
pub fn load(layouts: &BTreeMap<String, String>) {
    let (mut o, mut w) = (ORDERS.lock().unwrap(), WIDTHS.lock().unwrap());
    o.clear();
    w.clear();
    for (k, v) in layouts {
        if let Some(table) = k.strip_prefix(PREFIX) {
            o.insert(table.into(), v.split(',').filter_map(|n| n.trim().parse().ok()).collect());
        } else if let Some(table) = k.strip_prefix(WIDTH_PREFIX) {
            // "column=width,…"
            let parse = |p: &str| {
                let (c, px) = p.split_once('=')?;
                Some((c.trim().parse().ok()?, px.trim().parse().ok()?))
            };
            w.insert(table.into(), v.split(',').filter_map(parse).collect());
        }
    }
}

/// Writes the orders and widths back into the layouts (on exit).
pub fn store(layouts: &mut BTreeMap<String, String>) {
    layouts.retain(|k, _| !k.starts_with(PREFIX) && !k.starts_with(WIDTH_PREFIX));
    for (t, order) in ORDERS.lock().unwrap().iter() {
        layouts.insert(format!("{PREFIX}{t}"), order.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    }
    for (t, w) in WIDTHS.lock().unwrap().iter().filter(|(_, w)| !w.is_empty()) {
        let v: Vec<String> = w.iter().map(|(c, px)| format!("{c}={px:.0}")).collect();
        layouts.insert(format!("{WIDTH_PREFIX}{t}"), v.join(","));
    }
}

/// Forgets every order and width ("Reset layout").
pub fn reset() {
    ORDERS.lock().unwrap().clear();
    WIDTHS.lock().unwrap().clear();
}

/// The width the user last gave column `c` of `table`, if they resized it.
pub fn saved_width(table: &str, c: usize) -> Option<f32> {
    WIDTHS.lock().unwrap().get(table).and_then(|w| w.get(&c)).copied()
}

/// Saves a column's width when it changed while the mouse button is held (a divider drag); a
/// change with the button up is the table fitting the window, which isn't the user's choice.
pub fn track_width(ctx: &egui::Context, table: &str, c: usize, px: f32, held: bool) {
    let id = egui::Id::unique(("col-width", table, c));
    let prev: Option<f32> = ctx.data_mut(|d| {
        let prev = d.get_temp(id);
        d.insert_temp(id, px);
        prev
    });
    if held && prev.is_some_and(|w| (w - px).abs() >= 0.5) {
        remember_width(table, c, px);
    }
}

/// Remembers a column's width when the user has resized it (called while its divider is held, so
/// columns that were never touched keep following their automatic width).
pub fn remember_width(table: &str, c: usize, px: f32) {
    let px = px.round();
    let mut w = WIDTHS.lock().unwrap();
    let t = w.entry(table.into()).or_default();
    if t.get(&c) != Some(&px) {
        t.insert(c, px);
    }
}

/// The display order of `table`'s `n` columns. A saved order that doesn't fit (the table's
/// columns changed since) is dropped.
/// Gap between table columns. egui_extras draws the divider in the middle of it, so text sits half
/// of this from the line; egui's usual 8 px left left-aligned text almost touching it.
pub const GAP: f32 = 16.0;
/// The normal gap between widgets, for cells that hold several pieces (name, count, role).
pub const CELL_GAP: f32 = 6.0;

/// A table builder with the table gap. Cells with several widgets should call `cell_gap`.
pub fn table(ui: &mut Ui) -> egui_extras::TableBuilder<'_> {
    ui.spacing_mut().item_spacing.x = GAP;
    // Text too long for its column ends in "…", and hovering it shows the whole text (egui's
    // labels do that by themselves once they truncate instead of clip).
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    // The column divider under the pointer, and while it's dragged to resize: egui_extras draws it
    // with the hovered/active outline, which the theme turns off elsewhere (so it vanished).
    let v = &mut ui.style_mut().visuals;
    v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0, v.text_color().gamma_multiply(0.5));
    v.widgets.active.bg_stroke = egui::Stroke::new(2.0, v.hyperlink_color);
    egui_extras::TableBuilder::new(ui)
}

/// Text in a table cell: cut to the column with "…" and, only when it was cut, the whole text on
/// hover in normal bright text. (egui's own version copies the cell's colour, so muted columns got
/// a dim, hard-to-read tooltip.)
pub fn text(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    text_tip(ui, text, None::<fn(&mut Ui)>)
}

/// `text` with its own tooltip, which replaces the cut-off text's (so it should include it).
pub fn text_tip(ui: &mut Ui, text: impl Into<egui::WidgetText>, tip: Option<impl FnOnce(&mut Ui)>) -> Response {
    let (pos, galley, resp) = egui::Label::new(text).truncate().show_tooltip_when_elided(false).layout_in_ui(ui);
    if ui.is_rect_visible(resp.rect) {
        ui.painter().galley(pos, galley.clone(), ui.visuals().text_color());
    }
    // At the pointer and following it, rather than pinned to the cell's left edge.
    if let Some(tip) = tip {
        resp.on_hover_ui_at_pointer(tip)
    } else if galley.elided {
        let full = galley.text().to_string();
        resp.on_hover_ui_at_pointer(|ui| {
            ui.label(full);
        })
    } else {
        resp
    }
}

/// Inside a cell: back to the normal gap between widgets.
pub fn cell_gap(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = CELL_GAP;
}

pub fn order(table: &str, n: usize) -> Vec<usize> {
    let o = ORDERS.lock().unwrap();
    match o.get(table) {
        Some(v) if v.len() == n && (0..n).all(|i| v.contains(&i)) => v.clone(),
        _ => (0..n).collect(),
    }
}

/// Collects the header cells of one frame, in display order, and handles a drag between them.
#[derive(Default)]
pub struct HeaderDrag {
    rects: Vec<Rect>,
    dragging: Option<(usize, bool)>, // (display position, released this frame)
}

impl HeaderDrag {
    /// Call for each header cell in display order. The response needs drag sense.
    pub fn track(&mut self, r: &Response) {
        if r.dragged() || r.drag_stopped() {
            self.dragging = Some((self.rects.len(), r.drag_stopped()));
        }
        self.rects.push(r.rect);
    }

    /// Each header's width this frame, in display order (shows a column the user resized).
    pub fn widths(&self) -> Vec<f32> {
        self.rects.iter().map(|r| r.width()).collect()
    }

    /// While the mouse is held on a column divider, draw it in the accent colour from the moment of
    /// the press (egui_extras only does once the pointer moves, so a still hold showed nothing).
    pub fn held_divider(&self, ui: &Ui, accent: egui::Color32) {
        // Drawn where a divider still is within a few pixels of the press. Once the user resizes,
        // the divider moves away from that spot, this stops, and egui_extras' own line takes over.
        let Some(origin) = ui.input(|i| i.pointer.any_down().then(|| i.pointer.press_origin()).flatten()) else {
            return;
        };
        let (Some(first), Some(last)) = (self.rects.first(), self.rects.last()) else { return };
        // Below the header to the bottom of the visible table area.
        let ys = egui::Rangef::new(first.top(), ui.clip_rect().bottom().min(ui.max_rect().bottom()));
        if !ys.contains(origin.y) || origin.x > last.right() + GAP {
            return;
        }
        for r in &self.rects {
            // egui_extras puts the divider half a gap to the right of each column.
            let x = r.right() + GAP / 2.0;
            if (origin.x - x).abs() <= 5.0 {
                ui.painter().vline(x, ys, egui::Stroke::new(2.0, accent));
                return;
            }
        }
    }

    /// After the table: draws where a dragged header will land and, when it's dropped, returns
    /// the new order of `order`.
    pub fn finish<T: Clone>(self, ui: &Ui, order: &[T], accent: egui::Color32) -> Option<Vec<T>> {
        let (from, released) = self.dragging?;
        let pos = ui.ctx().pointer_latest_pos()?;
        let to = self.rects.iter().filter(|r| pos.x > r.center().x).count();
        if released {
            return moved(order, from, to);
        }
        let first = self.rects.first()?;
        let x = self.rects.get(to).map_or_else(|| self.rects.last().map_or(first.right(), |r| r.right()), |r| r.left());
        ui.painter().vline(x, first.y_range(), egui::Stroke::new(2.0, accent));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        None
    }
}

/// `order` with the item at `from` moved to sit before position `to` (`order.len()` = the end).
/// `None` when that leaves it where it was.
fn moved<T: Clone>(order: &[T], from: usize, to: usize) -> Option<Vec<T>> {
    if from >= order.len() || to == from || to == from + 1 {
        return None;
    }
    let mut v = order.to_vec();
    let item = v.remove(from);
    v.insert(if to > from { to - 1 } else { to }, item);
    Some(v)
}

/// Saves a new order for `table`.
pub fn set(table: &str, order: Vec<usize>) {
    ORDERS.lock().unwrap().insert(table.into(), order);
}

/// A column header that looks clickable: hover background, hand cursor, and a drawn sort arrow.
/// The whole-system total sits on top (when the column has one), the name below.
pub fn header(
    ui: &mut Ui,
    title: &str,
    sum: Option<String>,
    dir: Option<SortDir>,
    right: bool,
    p: Palette,
) -> Response {
    let rect = ui.max_rect();
    let resp = ui
        .interact(rect, ui.next_auto_id(), egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    super::controls::hover_fill(ui, rect.expand2(egui::vec2(4.0, 0.0)), &resp, false, p);
    let color = if dir.is_some() || resp.hovered() { p.text } else { p.muted };
    let font = egui::FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(title.to_owned(), font, color);
    let arrow_w = if dir.is_some() { 12.0 } else { 0.0 };
    let total = galley.size().x + arrow_w;
    let x0 = if right { rect.right() - 6.0 - total } else { rect.left() + 2.0 };
    // The name sits on the lower line; the total (if any) on the upper one.
    let name_y = rect.bottom() - 12.0;
    let y = name_y - galley.size().y / 2.0;
    let text_w = galley.size().x;
    if let Some(sum) = sum {
        let g = ui.painter().layout_no_wrap(sum, egui::FontId::proportional(15.0), p.text);
        let sx = if right { rect.right() - 6.0 - g.size().x } else { rect.left() + 2.0 };
        ui.painter().galley(egui::pos2(sx, rect.top() + 14.0 - g.size().y / 2.0), g, p.text);
    }
    ui.painter().galley(egui::pos2(x0, y), galley, color);
    if let Some(d) = dir {
        // Centred on the name's capitals, not its text box.
        let c = egui::pos2(
            x0 + text_w + 7.0,
            crate::theme::cap_center_y(ui.painter(), egui::FontId::proportional(12.5), name_y),
        );
        let (w, h) = (3.5, 2.5);
        let pts = if d == SortDir::Desc {
            vec![c + egui::vec2(-w, -h), c + egui::vec2(w, -h), c + egui::vec2(0.0, h)]
        } else {
            vec![c + egui::vec2(-w, h), c + egui::vec2(w, h), c + egui::vec2(0.0, -h)]
        };
        ui.painter().add(egui::Shape::convex_polygon(pts, p.muted, egui::Stroke::NONE));
    }
    resp
}

/// A table's sort: which column (an index into its own column list, not the display order) and
/// which way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SortState {
    pub col: usize,
    pub asc: bool,
}

impl SortState {
    /// The arrow for column `c`'s header: `None` unless the table is sorted by it.
    pub fn dir(self, c: usize) -> Option<SortDir> {
        (self.col == c).then_some(if self.asc { SortDir::Asc } else { SortDir::Desc })
    }

    /// This sort, or `default` while its column is hidden (`shown` is false: a narrow card), so rows
    /// are never in an order no header explains. It comes back with the column.
    pub fn while_shown(self, shown: bool, default: SortState) -> SortState {
        if shown {
            self
        } else {
            default
        }
    }
}

/// Sorts by table, for this session only (not saved: a fresh start shows each table's default).
static SORTS: Mutex<BTreeMap<String, SortState>> = Mutex::new(BTreeMap::new());

/// `table`'s sort, or `default` when it hasn't been clicked yet this session.
pub fn sort(table: &str, default: SortState) -> SortState {
    SORTS.lock().unwrap().get(table).copied().unwrap_or(default)
}

/// A click on column `col`'s header: the same column flips, a new one starts in its own
/// direction (`asc` = text A→Z; numbers, sizes and dates start largest / newest first).
pub fn sort_click(table: &str, current: SortState, col: usize, asc: bool) {
    let next = if current.col == col { SortState { col, asc: !current.asc } } else { SortState { col, asc } };
    SORTS.lock().unwrap().insert(table.into(), next);
}

/// Compares two sort keys in the table's direction, with missing values (`None`) last either way.
pub fn by<T: PartialOrd>(a: Option<T>, b: Option<T>, asc: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    match (a, b) {
        (Some(a), Some(b)) => {
            let o = a.partial_cmp(&b).unwrap_or(Equal);
            if asc {
                o
            } else {
                o.reverse()
            }
        }
        (Some(_), None) => Less,
        (None, Some(_)) => Greater,
        (None, None) => Equal,
    }
}

/// A text sort key: case-insensitive, and empty text counts as missing (sorts last).
pub fn text_key(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.to_lowercase())
}

/// A version number's sort key, part by part, so "10.0" sorts after "9.2" (as text it wouldn't).
/// Each dot-separated part is its leading number, then whatever follows it, case-insensitive.
pub fn version_key(s: &str) -> Option<Vec<(u64, String)>> {
    text_key(s)?;
    Some(
        s.trim()
            .split('.')
            .map(|part| {
                let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                (part[..digits].parse().unwrap_or(0), part[digits..].to_lowercase())
            })
            .collect(),
    )
}

/// How wide a `Table` column is, built like `egui_extras::Column` (which keeps its numbers to
/// itself, so a table couldn't work out how to fit).
#[derive(Clone, Copy)]
pub struct Column {
    size: Size,
    min: f32,
    clip: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Initial(f32),
    Remainder,
}

impl Column {
    pub fn initial(px: f32) -> Self {
        Column { size: Size::Initial(px), min: 0.0, clip: false }
    }
    pub fn remainder() -> Self {
        Column { size: Size::Remainder, ..Self::initial(0.0) }
    }
    /// Never narrower than this, however little room there is.
    pub fn at_least(self, min: f32) -> Self {
        Column { min, ..self }
    }
    pub fn clip(self, clip: bool) -> Self {
        Column { clip, ..self }
    }

    /// The width it would like, given room.
    fn wanted(self) -> f32 {
        match self.size {
            Size::Initial(px) => px.max(self.min),
            Size::Remainder => self.min,
        }
    }

    fn build(self, width: f32) -> egui_extras::Column {
        match self.size {
            Size::Initial(_) => egui_extras::Column::initial(width),
            Size::Remainder => egui_extras::Column::remainder(),
        }
        .at_least(self.min)
        .clip(self.clip)
    }
}

/// Widths for (wanted, minimum) columns in `room`: as wanted if they fit, otherwise each gives up
/// the same share of what it can spare.
fn fit(cols: &[(f32, f32)], room: f32) -> Vec<f32> {
    let over = cols.iter().map(|c| c.0).sum::<f32>() - room;
    let spare: f32 = cols.iter().map(|c| c.0 - c.1).sum();
    let share = if over > 0.0 && spare > 0.0 { (over / spare).min(1.0) } else { 0.0 };
    cols.iter().map(|(want, min)| want - (want - min) * share).collect()
}

/// One column of a `Table`.
#[derive(Clone, Copy)]
pub struct Col {
    pub title: &'static str,
    pub width: Column,
    /// The first click sorts A→Z / smallest first (text); otherwise largest / newest first.
    pub asc_first: bool,
    /// Header and cell sit on the right.
    pub numeric: bool,
    /// Stays after the reorderable columns, with no header and no sort (Sensors' chart, Open/Delete).
    pub pinned: bool,
    /// Drawn this frame (a narrow card can hide a column but keep its place in the saved order).
    pub shown: bool,
}

impl Col {
    /// A text column: left-aligned, first click sorts A→Z.
    pub fn text(title: &'static str, width: Column) -> Self {
        Col { title, width, asc_first: true, numeric: false, pinned: false, shown: true }
    }
    /// A number column: right-aligned, first click sorts largest first.
    pub fn num(title: &'static str, width: Column) -> Self {
        Col { asc_first: false, numeric: true, ..Self::text(title, width) }
    }
    /// An unnamed column kept last (must come after the others in the list).
    pub fn pinned(width: Column) -> Self {
        Col { pinned: true, ..Self::text("", width) }
    }
    /// Which way the first click sorts, when it isn't the usual one for text / numbers.
    pub fn asc_first(self, asc: bool) -> Self {
        Col { asc_first: asc, ..self }
    }
    pub fn shown(self, shown: bool) -> Self {
        Col { shown, ..self }
    }
}

use super::select::Selection;

pub(super) fn selection_id(table: &str) -> egui::Id {
    egui::Id::unique(("table-keys", table))
}

/// What a row's menu or a key should act on: every selected row (as positions among `rows`,
/// top to bottom) when `r` is one of them, otherwise just `r`. `row_id` is the one passed to
/// `Table::keyboard`.
pub fn targets(
    ctx: &egui::Context,
    table: &str,
    r: usize,
    rows: usize,
    row_id: &dyn Fn(usize) -> egui::Id,
) -> Vec<usize> {
    let sel: Selection<egui::Id> = ctx.data(|d| d.get_temp(selection_id(table))).unwrap_or_default();
    if sel.contains(&row_id(r)) {
        sel.indices(rows, row_id)
    } else {
        vec![r]
    }
}

/// A sortable table whose headers drag to reorder, keyed by `key` (the saved order and the sort).
/// The page sorts its own rows (with `sort`, `by`, `text_key`); this draws them.
pub struct Table<'a> {
    key: &'a str,
    cols: &'a [Col],
    header_h: f32,
    row_h: f32,
    vscroll: bool,
    striped: Option<bool>,
    row_id: Option<&'a dyn Fn(usize) -> egui::Id>,
    space: Option<&'a dyn Fn(usize)>,
    enter: Option<&'a dyn Fn(usize)>,
    menus: bool,
}

impl<'a> Table<'a> {
    /// Space on the selected row runs `f` (e.g. toggles its checkbox, which isn't a Tab stop).
    pub fn on_space(self, f: &'a dyn Fn(usize)) -> Self {
        Table { space: Some(f), ..self }
    }
    /// Enter on the selected row runs `f` instead of opening its menu.
    pub fn on_enter(self, f: &'a dyn Fn(usize)) -> Self {
        Table { enter: Some(f), ..self }
    }
    pub fn new(key: &'a str, cols: &'a [Col]) -> Self {
        Table {
            key,
            cols,
            header_h: 24.0,
            row_h: 24.0,
            vscroll: true,
            striped: None,
            row_id: None,
            space: None,
            enter: None,
            menus: false,
        }
    }
    /// Rows can be selected (click, or the keyboard once Tab reaches the table): ↑/↓, Page Up/Down,
    /// Home/End and Ctrl+↑/↓ move, Enter, the Menu key or Shift+F10 open the row's menu (draw it
    /// with `keys::row_menu` in `on_row`). `row_id` names a row stably, so the selection follows
    /// it when the list re-reads or re-sorts.
    pub fn keyboard(self, row_id: &'a dyn Fn(usize) -> egui::Id) -> Self {
        Table { row_id: Some(row_id), menus: true, ..self }
    }
    /// The same for a table whose rows have no menu: they can be selected and moved through.
    pub fn selectable(self, row_id: &'a dyn Fn(usize) -> egui::Id) -> Self {
        Table { row_id: Some(row_id), ..self }
    }
    pub fn header_height(self, h: f32) -> Self {
        Table { header_h: h, ..self }
    }
    pub fn row_height(self, h: f32) -> Self {
        Table { row_h: h, ..self }
    }
    /// No scroll area of its own (the table sits in a card or a scrolling page).
    pub fn no_vscroll(self) -> Self {
        Table { vscroll: false, ..self }
    }
    pub fn striped(self, striped: bool) -> Self {
        Table { striped: Some(striped), ..self }
    }

    /// Draws `rows` rows. `cell(ui, row, col)` draws one cell (`col` indexes `cols`; numeric ones
    /// are already right-aligned); `on_row(row, response)` gets each row's response, e.g. for a
    /// context menu. A header click updates the sort; a header drop saves the new order.
    pub fn show(
        self,
        ui: &mut Ui,
        sort: SortState,
        p: Palette,
        rows: usize,
        mut cell: impl FnMut(&mut Ui, usize, usize),
        mut on_row: impl FnMut(usize, Response),
    ) {
        let (key, cols) = (self.key, self.cols);
        let n = cols.iter().take_while(|c| !c.pinned).count();
        let order = order(key, n);
        // Shown columns in display order: the reorderable ones, then the pinned ones.
        let shown: Vec<usize> = order.iter().copied().chain(n..cols.len()).filter(|&c| cols[c].shown).collect();
        let dragged = shown.iter().filter(|&&c| c < n).count();
        let mut drag = HeaderDrag::default();
        let mut clicked = None;
        let (held, ctx) = (ui.input(|i| i.pointer.primary_down()), ui.ctx().clone());
        // The selected rows (see `keyboard` and `widgets::select`), kept by row id across frames.
        let focus_id = selection_id(key);
        let mut sel: Selection<egui::Id> = ctx.data(|d| d.get_temp(focus_id)).unwrap_or_default();
        let at = self.row_id.and_then(|f| sel.cursor_index(rows, f));
        let mut scroll_to = None;
        let mut menu_for = None;
        let mut row_clicked = false;
        if let Some(f) = self.row_id.filter(|_| super::keys::list_has_keys(ui, focus_id)) {
            if let Some((i, extend)) = super::keys::list_step(ui, at, rows) {
                sel.moved(i, extend, rows, f);
                scroll_to = Some(i);
            } else if super::keys::select_all(ui) {
                sel.all(rows, f);
            } else if let Some(i) = at {
                let pressed = |k| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
                if let Some(f) = self.enter.filter(|_| pressed(egui::Key::Enter)) {
                    f(i);
                } else if self.menus && (pressed(egui::Key::Enter) || super::keys::menu_key(&ctx)) {
                    menu_for = at;
                } else if let Some(f) = self.space.filter(|_| pressed(egui::Key::Space)) {
                    f(i);
                }
            }
        }
        let top = ui.cursor().min;
        // egui_extras lays the table out a few pixels wider than it's given (its edge padding),
        // so a right-aligned last column ("1,091 MB") was cut by the card's edge. The process list
        // does the same trim.
        ui.set_max_width(ui.available_width() - 8.0);
        // egui_extras keeps the width of every column that can be resized, so in a narrow window the
        // last columns were pushed out of sight. They're fitted to the room there is, again for each
        // frame where that changes (a column counts as not resizable for that frame, so it follows).
        let (width, width_id) = (ui.available_width(), egui::Id::unique(("table-width", key)));
        let refit = ctx.data_mut(|d| {
            let before: Option<f32> = d.get_temp(width_id);
            d.insert_temp(width_id, width);
            before.is_some_and(|w| w != width)
        });
        let gutter = self.vscroll;
        let widths: Vec<Column> = shown
            .iter()
            .map(|&c| match saved_width(key, c) {
                // The user's own width; text past the edge is cut as everywhere else.
                Some(px) => Column::initial(px).at_least(40.0).clip(true),
                None => cols[c].width,
            })
            .collect();
        let gaps = GAP * shown.len().saturating_sub(1) as f32 + if gutter { GAP + 1.0 } else { 0.0 };
        let fitted = fit(&widths.iter().map(|w| (w.wanted(), w.min)).collect::<Vec<_>>(), width - gaps);
        let mut t = table(ui)
            // Widths are stored by position, so a new order starts from fresh widths.
            .id_salt((key, &shown))
            // Every table's columns can be resized by dragging the dividers.
            .resizable(true)
            // Rows take clicks, so `on_row` can open right-click menus (without this, egui never
            // reports the click and the Services/Startup/Drivers menus couldn't open).
            // Clicks, but rows don't each take keyboard focus: Tab would step through every row.
            .sense(egui::Sense::CLICK)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        if !self.vscroll {
            t = t.vscroll(false);
        }
        if let Some(s) = self.striped {
            t = t.striped(s);
        }
        if let Some(i) = scroll_to {
            t = t.scroll_to_row(i, None);
        }
        for i in 0..shown.len() {
            // No handle after the last column: it only resized empty space, and sat right beside
            // the scrollbar, where it got grabbed by mistake.
            let last = i + 1 == shown.len();
            let col = Column { clip: widths[i].clip || refit, ..widths[i] }.build(fitted[i]);
            t = t.column(if last || refit { col.resizable(false) } else { col });
        }
        // The scrollbar floats over the table's right edge, so a right-aligned last column ("1,766
        // MB") had its end under the bar. An empty sliver after it adds one column gap there, which
        // the bar fits in; header and values move together, so they stay lined up.
        if gutter {
            t = t.column(egui_extras::Column::exact(1.0).resizable(false));
        }
        t.header(self.header_h, |mut h| {
            for (i, &c) in shown.iter().enumerate() {
                let (rect, _) = h.col(|ui| {
                    if cols[c].pinned {
                        return;
                    }
                    let r = header(ui, cols[c].title, None, sort.dir(c), cols[c].numeric, p);
                    drag.track(&r);
                    if r.clicked() {
                        clicked = Some(c);
                    }
                });
                if i + 1 < shown.len() {
                    track_width(&ctx, key, c, rect.width(), held && !refit);
                }
            }
            if gutter {
                h.col(|_| {});
            }
        })
        .body(|body| {
            body.rows(self.row_h, rows, |mut row| {
                let i = row.index();
                if let Some(f) = self.row_id {
                    row.set_selected(sel.contains(&f(i)));
                }
                for &c in &shown {
                    row.col(|ui| {
                        if cols[c].numeric {
                            right(ui, |ui| cell(ui, i, c));
                        } else {
                            cell(ui, i, c);
                        }
                    });
                }
                if gutter {
                    row.col(|_| {});
                }
                let resp = row.response();
                if let Some(f) = self.row_id {
                    if resp.clicked() || resp.secondary_clicked() {
                        if resp.clicked() {
                            let m = resp.ctx.input(|i| i.modifiers);
                            sel.click(i, m.command, m.shift, rows, f);
                        } else {
                            sel.secondary(i, f);
                        }
                        // Stored now, so this row's menu (drawn in `on_row`) sees it.
                        ctx.data_mut(|d| d.insert_temp(focus_id, sel.clone()));
                        row_clicked = true;
                    }
                    if menu_for == Some(i) {
                        super::keys::open_menu(&resp);
                    }
                }
                on_row(i, resp);
            });
        });
        if let Some(f) = self.row_id {
            let rect = egui::Rect::from_min_max(top, ui.min_rect().max);
            let stop = super::keys::list_stop(ui, rect, focus_id, row_clicked);
            // Tab into a table with nothing selected starts on its first row. A click brings focus too,
            // but it already chose the row.
            if stop.gained_focus() && !row_clicked && sel.cursor_index(rows, f).is_none() && rows > 0 {
                sel = Selection::only(f(0));
            }
            ctx.data_mut(|d| d.insert_temp(focus_id, sel));
        }
        drag.held_divider(ui, p.accent);
        if let Some(moved) = drag.finish(ui, &shown[..dragged], p.accent) {
            // Put the shown columns' new order back into the full one (hidden ones keep their places).
            let mut it = moved.into_iter();
            set(key, order.iter().map(|&c| if cols[c].shown { it.next().unwrap_or(c) } else { c }).collect());
        }
        if let Some(c) = clicked {
            sort_click(key, sort, c, cols[c].asc_first);
        }
    }
}

/// Lays out a numeric cell's content right-aligned, with the same right padding as the process list.
pub fn right(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.add_space(6.0);
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::{fit, moved};

    // In a narrow window the last columns (a service's PID, an app's energy) were pushed past the
    // edge while the others kept their full width.
    #[test]
    fn columns_shrink_to_fit_before_any_is_cut_off() {
        let cols = [(240.0, 120.0), (150.0, 80.0), (64.0, 64.0)];
        let narrow = fit(&cols, 360.0);
        assert!((narrow.iter().sum::<f32>() - 360.0).abs() < 0.01);
        assert!(narrow.iter().zip(&cols).all(|(w, c)| *w >= c.1));
        // No room even for the minimums: they hold, rather than going on towards zero.
        assert_eq!(fit(&cols, 100.0), [120.0, 80.0, 64.0]);
    }

    // Off-by-one when dropping to the right: the item's own slot disappears once it's removed.
    #[test]
    fn drop_positions() {
        let v = [0, 1, 2, 3];
        assert_eq!(moved(&v, 2, 1), Some(vec![0, 2, 1, 3])); // CPU before Memory
        assert_eq!(moved(&v, 0, 4), Some(vec![1, 2, 3, 0])); // to the end
        assert_eq!(moved(&v, 1, 3), Some(vec![0, 2, 1, 3]));
        assert_eq!(moved(&v, 1, 1), None);
        assert_eq!(moved(&v, 1, 2), None);
    }
}
