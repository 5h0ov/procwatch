//! The full process list: tree ("By app") or flat, search, sortable columns, and a sort that
//! pauses while the pointer is over the list so rows don't move under the cursor.
mod cache;
mod cells;
pub use cells::process_label;
pub use tooltip::process_details;
mod columns;
mod keyboard;
mod menu;
mod tooltip;

use crate::theme::Palette;
use crate::widgets::tip::tip;
use egui::{Align, Layout, RichText, Sense, Ui};
use egui_extras::Column as TCol;
use procwatch_core::actions::ProcessAction;
use procwatch_core::model::{Pid, Snapshot};
use procwatch_core::settings::{Column, Settings};
use procwatch_core::sort::StableSorter;
use procwatch_core::view::{visible_rows, VisibleRow};
use std::collections::HashSet;

const ROW_H: f32 = 24.0;

/// Readings before the order can be held. The first one after start covers a moment too short to
/// rank by, and some columns (GPU, Network) have no values yet: held from there, the list stayed in
/// that order for as long as the pointer was over it.
const SETTLED: u8 = 3;

/// A process for the selection: its PID and start time, so a selected process that ends isn't
/// replaced by a new one the OS gives the same PID (Delete would then end that one).
type ProcId = (Pid, Option<u64>);

fn proc_id(r: &procwatch_core::model::ProcessRow) -> ProcId {
    (r.pid, r.start_time)
}

/// The process list's focus id (one Tab stop for the whole list).
const LIST_FOCUS: &str = "process-list-focus";

/// `n` and every row under it that has children: what "Expand all" opens (and "Collapse all"
/// closes, so reopening the row later doesn't spring the whole branch open again).
fn branches(n: &procwatch_core::tree::TreeNode) -> Vec<Pid> {
    let mut out = vec![n.row.pid];
    for c in n.children.iter().filter(|c| !c.children.is_empty()) {
        out.extend(branches(c));
    }
    out
}

#[derive(Default)]
pub struct ProcessList {
    sorter: StableSorter,
    search: String,
    expanded: HashSet<Pid>,
    /// The selected processes (Ctrl/Shift+click, Shift+arrows, Ctrl+A; see `widgets::select`).
    selection: crate::widgets::select::Selection<ProcId>,
    /// While paused, the list shows this frozen snapshot (order and values) until resumed.
    paused: Option<Snapshot>,
    /// Pointer over the list: keep the row order still (values keep updating) so rows don't move away.
    hovering: bool,
    /// Readings sorted so far, up to `SETTLED`.
    readings: u8,
    /// Rebuilt only when the snapshot or a view option changes, not every frame.
    cache: Option<cache::Cache>,
    /// Column sets before each change, for Ctrl+Z / Ctrl+Y.
    column_history: crate::widgets::undo::History<Vec<Column>>,
}

impl ProcessList {
    /// Returns the actions chosen this frame: one per selected process when the menu or a key
    /// acted on a selection of several.
    pub fn ui(&mut self, ui: &mut Ui, live: &Snapshot, s: &mut Settings, p: Palette) -> Vec<ProcessAction> {
        let mut action = None;
        let mut toggle_pause = false;
        let mut search_focused = false;
        ui.horizontal(|ui| {
            search_focused =
                crate::widgets::search::search(ui, &mut self.search, "Search name, PID or command line", 280.0, p)
                    .has_focus();
            ui.add_space(8.0);
            super::controls::segmented(ui, &mut s.group_by_app, [(true, "By app"), (false, "Flat")]);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if self.paused.is_some() { "Resume" } else { "Pause" };
                let b = egui::Button::new(RichText::new(label).size(12.5)).selected(self.paused.is_some());
                toggle_pause = tip(super::access::add(ui, b, label), "Freeze the list").clicked();
                ui.add_space(8.0);
                let shown = self.paused.as_ref().unwrap_or(live);
                // The same processes the list shows: "By app" leaves out System Idle Process.
                let n = shown.processes.iter().filter(|r| !s.group_by_app || r.pid != 0).count();
                let count = format!("{n} processes");
                let texts = if self.paused.is_some() {
                    vec![format!("Paused · {count}"), count]
                } else if self.hovering && self.readings >= SETTLED {
                    let long = format!("Order held while the pointer is here · {count}");
                    vec![long, format!("Order held · {count}"), count]
                } else {
                    vec![count]
                };
                crate::widgets::text::hint_that_fits(ui, texts, p);
            });
        });
        if toggle_pause {
            self.paused = if self.paused.is_some() { None } else { Some(live.clone()) };
        }
        let paused = self.paused.take();
        let snap = paused.as_ref().unwrap_or(live);
        ui.add_space(6.0);

        // A saved column this session can't fill (Network without administrator) is hidden, not
        // forgotten: it comes back when procwatch next runs elevated.
        let cols: Vec<Column> = s.columns.iter().copied().filter(|c| columns::available(*c)).collect();
        let sort = columns::shown_sort(s.sort, &cols);
        self.refresh_cache(snap, s, sort);
        let cache = self.cache.as_ref().expect("cache filled");
        // Searching doesn't expand anything: matching apps stay at the top level, best first,
        // and open like any other row to show the matches inside.
        let rows = visible_rows(&cache.nodes, &self.expanded, false);
        let list_id = egui::Id::unique(LIST_FOCUS);
        // Focused after Tab into it or a click on a row (see `keys::list_stop` below).
        let list_focused = ui.memory(|m| m.has_focus(list_id)) && crate::widgets::keys::free(ui.ctx());
        let k = keyboard::keyboard(&mut self.selection, ui, &rows, search_focused, list_focused, list_id);
        let (scroll_to, key_toggle) = (k.scroll_to, k.toggle);
        let menu_for = if k.menu { self.selection.cursor().copied() } else { None };
        let id_at = |i: usize| proc_id(&rows[i].node.row);
        if k.action.is_some() {
            action = k.action;
        }

        let mut toggle: Option<Pid> = None;
        let mut menu_expand: Option<(Vec<Pid>, bool)> = None;
        let mut row_clicked = false;
        let mut new_sort = None;
        let mut new_columns: Option<Vec<Column>> = None;
        // Headers can be dragged sideways to reorder columns.
        let mut drag = crate::widgets::columns::HeaderDrag::default();
        // The widths planned for this frame and the preferences they came from (see below).
        let mut planned: Vec<f32> = Vec::new();
        let mut plan_pref: Vec<f32> = Vec::new();
        // Scrolls sideways when the chosen columns don't fit.
        let out =
            egui::ScrollArea::horizontal().id_salt("process-hscroll").auto_shrink([false, false]).show(ui, |ui| {
                // Fill the visible width exactly; the table's own edge padding would otherwise push it a
                // few pixels over and show a scrollbar for nothing.
                let avail = ui.available_width() - 8.0;
                ui.set_max_width(avail);
                // Columns grow and shrink with the window, keeping their proportions, down to a readable
                // minimum; below that the table scrolls sideways.
                let gap = crate::widgets::columns::GAP;
                // Minus the vertical scrollbar's own strip and a pixel of rounding, or the columns
                // come out a few pixels wider than the card and a sideways scrollbar appears.
                let bar = ui.spacing().scroll.allocated_width() + 2.0;
                let room = (avail - bar - gap * cols.len().saturating_sub(1) as f32).max(0.0);
                (planned, plan_pref) = columns::plan(&cols, room);
                let mut table = crate::widgets::columns::table(ui)
                    // egui keeps a resizable column's width once it has one, so the table is re-created
                    // (new id) when the width changes enough to matter, and the new widths apply.
                    // Widths are stored by position, so a new order starts fresh too.
                    .id_salt(("process-table", &cols, (avail / 4.0) as i32))
                    .striped(false)
                    .resizable(true)
                    // Rows take clicks but not focus: the list is one Tab stop (`LIST_FOCUS`), and the
                    // arrow keys move inside it, as in Task Manager.
                    .sense(Sense::CLICK)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .auto_shrink([false, false]);
                // Keep the row moved to with the keyboard in view.
                if let Some(i) = scroll_to {
                    table = table.scroll_to_row(i, None);
                }
                for (i, (c, w)) in cols.iter().zip(&planned).enumerate() {
                    // No handle after the last column (it sat beside the scrollbar and got grabbed
                    // by mistake; it only resized empty space).
                    let col = TCol::initial(*w).at_least(columns::base_width(*c).1).resizable(i + 1 < cols.len());
                    table = table.column(if columns::numeric(*c) { col } else { col.clip(true) });
                }
                table
                    .header(44.0, |mut h| {
                        for c in &cols {
                            h.col(|ui| {
                                let k = columns::sort_key(*c);
                                let dir = (sort.0 == k).then_some(sort.1);
                                let r = crate::widgets::columns::header(
                                    ui,
                                    columns::header(*c),
                                    columns::column_total(*c, snap),
                                    dir,
                                    columns::numeric(*c),
                                    p,
                                );
                                let r = if *c == Column::Power {
                                    crate::widgets::tip::tip_ui(r, |ui| tooltip::power_tip(ui, p))
                                } else if *c == Column::Network {
                                    crate::widgets::tip::tip_ui(r, |ui| tooltip::network_tip(ui, snap, p))
                                } else {
                                    tip(r, "Sort · right-click for columns")
                                };
                                drag.track(&r);
                                if r.clicked() {
                                    new_sort = Some(columns::next_sort(sort, k));
                                }
                                // Stays open while ticking columns; a click outside closes it.
                                egui::Popup::context_menu(&r)
                                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                                    .show(|ui| columns::column_picker(ui, &mut new_columns, &cols, p));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(ROW_H, rows.len(), |mut row| {
                            let i = row.index();
                            let r: &VisibleRow = &rows[i];
                            row.set_selected(self.selection.contains(&proc_id(&r.node.row)));
                            for c in &cols {
                                row.col(|ui| cells::cell(ui, *c, r, cache, s, p, &mut toggle));
                            }
                            let resp = row.response();
                            if resp.clicked() {
                                let m = resp.ctx.input(|i| i.modifiers);
                                self.selection.click(i, m.command, m.shift, rows.len(), id_at);
                                // So the arrow keys and Delete work on the list after a click.
                                row_clicked = true;
                            } else if resp.secondary_clicked() {
                                self.selection.secondary(i, id_at);
                                row_clicked = true;
                            }
                            if menu_for == Some(proc_id(&r.node.row)) {
                                crate::widgets::keys::open_menu(&resp);
                            }
                            let many =
                                if self.selection.contains(&proc_id(&r.node.row)) { self.selection.len() } else { 1 };
                            crate::widgets::keys::row_menu(&resp, |ui| {
                                if let Some(a) = menu::context_menu(ui, r.node, many, &self.expanded, &mut menu_expand)
                                {
                                    action = Some(a);
                                    ui.close();
                                }
                                if menu_expand.is_some() {
                                    ui.close();
                                }
                            });
                        });
                    })
            });
        columns::keep_dragged(&cols, &planned, &plan_pref, &drag.widths());
        drag.held_divider(ui, p.accent);
        if let Some(c) = drag.finish(ui, &cols, p.accent) {
            new_columns = Some(c);
        }
        // The list's one Tab stop, over the rows; the focus ring outlines the whole list.
        let target = crate::widgets::keys::list_stop(ui, out.inner_rect, list_id, row_clicked);
        if target.gained_focus() && self.selection.is_empty() && !rows.is_empty() {
            self.selection = crate::widgets::select::Selection::only(proc_id(&rows[0].node.row));
        }
        // A menu entry or key chosen for a row inside a selection of several acts on all of them.
        let actions = match action {
            Some(a) => menu::for_selection(a, &rows, &self.selection),
            None => Vec::new(),
        };
        let hovering = ui.ctx().pointer_hover_pos().is_some_and(|p| out.inner_rect.contains(p));
        // The table highlights the row the pointer was over in the previous frame. When the
        // pointer leaves, the rows re-sort in the same frame and that stale highlight landed on
        // whichever process moved into the row, until the next data update. One more frame now
        // clears it.
        if self.hovering && !hovering {
            ui.ctx().request_repaint();
        }
        self.hovering = hovering;
        self.paused = paused;

        if let Some(pid) = toggle {
            if !self.expanded.remove(&pid) {
                self.expanded.insert(pid);
            }
        }
        for (pids, open) in [key_toggle, menu_expand].into_iter().flatten() {
            for pid in pids {
                if open {
                    self.expanded.insert(pid);
                } else {
                    self.expanded.remove(&pid);
                }
            }
        }
        if let Some(ns) = new_sort {
            s.sort = ns;
        }
        if let Some(c) = new_columns {
            let c = columns::with_unavailable(c, &s.columns);
            if c != s.columns {
                self.column_history.push(std::mem::replace(&mut s.columns, c));
            }
        }
        // Ctrl+Z / Ctrl+Y undo and redo column changes (shown, hidden, reordered).
        if let Some(c) = self.column_history.shortcuts(ui, list_id.with("columns"), || s.columns.clone()) {
            s.columns = c;
        }
        actions
    }
}
