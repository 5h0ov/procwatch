//! Overview: metric cards and the full process list on a board of movable, resizable tiles.
use crate::theme::Palette;
use crate::widgets::board::{self, Board, Frame};
use crate::widgets::card::{self, CardKind};
use crate::widgets::process_list::ProcessList;
use egui::Ui;
use egui_tiles::{Container, Linear, LinearDir, TileId, Tiles, Tree};
use procwatch_core::actions::ProcessAction;
use procwatch_core::history::SystemHistory;
use procwatch_core::model::Snapshot;
use procwatch_core::settings::Settings;
use serde::{Deserialize, Serialize};

pub const LAYOUT_KEY: &str = "overview";
/// Cards every machine has; used until hardware has been read.
const BASIC_CARDS: [CardKind; 3] = [CardKind::Cpu, CardKind::Memory, CardKind::Power];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Pane {
    Card(CardKind),
    ProcessList,
}

pub struct Overview {
    board: Board<Pane>,
    pub list: ProcessList,
    /// False until the default layout has been rebuilt with this machine's cards (GPUs, temperature).
    fitted: bool,
}

/// Cards across the top (one per item in `cards`), the process list below.
pub fn default_tree(cards: Vec<CardKind>) -> Tree<Pane> {
    let mut tiles = Tiles::default();
    let cards: Vec<TileId> = cards.into_iter().map(|k| tiles.insert_pane(Pane::Card(k))).collect();
    let row = tiles.insert_horizontal_tile(cards);
    let list = tiles.insert_pane(Pane::ProcessList);
    let mut root = Linear::new(LinearDir::Vertical, vec![row, list]);
    root.shares.set_share(row, 1.0);
    root.shares.set_share(list, 4.0);
    let root = tiles.insert_container(Container::Linear(root));
    Tree::new(egui::Id::unique("overview-layout"), root, tiles)
}

fn has_list(t: &Tree<Pane>) -> bool {
    board::contains(t, |p| *p == Pane::ProcessList)
}

pub fn load(json: Option<&str>) -> Board<Pane> {
    Board::load(json, || default_tree(BASIC_CARDS.to_vec()), has_list)
}

impl Overview {
    pub fn new(settings: &Settings) -> Self {
        // Older versions kept the overview layout in `layout_json`.
        let json = settings.layouts.get(LAYOUT_KEY).map(String::as_str).or(settings.layout_json.as_deref());
        Self { board: load(json), list: ProcessList::default(), fitted: json.is_some() }
    }

    pub fn reset(&mut self) {
        self.board.reset(default_tree(BASIC_CARDS.to_vec()));
        self.fitted = false;
    }

    pub fn store(&self, settings: &mut Settings) {
        if let Some(j) = self.board.json() {
            settings.layouts.insert(LAYOUT_KEY.into(), j);
            settings.layout_json = None;
        }
    }

    /// Returns any process action and whether the layout changed and should be saved.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        hist: &SystemHistory,
        settings: &mut Settings,
        p: Palette,
    ) -> (Option<ProcessAction>, bool) {
        // A default (not user-arranged) layout gets this machine's cards once hardware has been read.
        // Hardware is read on its own thread; wait until it has reported (CPU topology is always there).
        if !self.fitted && !snap.hardware.cpu.cores.is_empty() {
            self.board.reset(default_tree(card::available_cards(snap)));
            self.fitted = true;
        }
        let mut action = None;
        let list = &mut self.list;
        let save = self.board.ui(ui, p, &|_| Frame::Raw, &mut |ui, pane| match pane {
            Pane::Card(k) => card::show(ui, *k, snap, hist, p),
            Pane::ProcessList => {
                let rect = ui.max_rect();
                ui.painter().rect(rect, 6.0, p.card, egui::Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
                // The whole card drags, like the other cards. Registered before the list, so its
                // search box, headers and rows keep their own clicks; empty spots drag the card.
                let drag = ui.interact(rect, ui.scope_id().with("list-drag"), egui::Sense::drag());
                let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(10.0)));
                if let Some(a) = list.ui(&mut inner, snap, settings, p) {
                    action = Some(a);
                }
                card::held(ui, rect, &drag, p);
                card::real_drag(ui, &drag)
            }
        });
        if save {
            self.store(settings);
        }
        (action, save)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches a saved layout that can't be read back (the user's arrangement lost on restart).
    #[test]
    fn layout_roundtrips() {
        let b = load(None);
        let back = load(Some(&b.json().unwrap()));
        assert_eq!(back.tree().root, b.tree().root);
        assert_eq!(back.tree().tiles.len(), b.tree().tiles.len());
    }

    // A damaged settings entry must fall back to the default board, not an empty page.
    #[test]
    fn corrupt_layout_gives_default() {
        assert!(has_list(load(Some("{not json")).tree()));
    }

    // A saved layout that lost the process list (it can't be closed) would leave no way to get it
    // back; such a layout is replaced by the default.
    #[test]
    fn layout_without_process_list_gives_default() {
        let mut tiles = Tiles::default();
        let c = tiles.insert_pane(Pane::Card(CardKind::Cpu));
        let t = Tree::new(egui::Id::unique("t"), c, tiles);
        assert!(has_list(load(Some(&serde_json::to_string(&t).unwrap())).tree()));
    }

    // Dropping a card onto another's centre makes egui_tiles tabs, which hide one card; catches
    // tabs surviving (or a card being lost while undoing them).
    #[test]
    fn tabs_become_side_by_side() {
        let mut tiles = Tiles::default();
        let a = tiles.insert_pane(Pane::Card(CardKind::Cpu));
        let b = tiles.insert_pane(Pane::ProcessList);
        let tabs = tiles.insert_tab_tile(vec![a, b]);
        let mut t = Tree::new(egui::Id::unique("t"), tabs, tiles);
        board::untab(&mut t);
        assert!(!t.tiles.iter().any(|(_, tile)| matches!(tile, egui_tiles::Tile::Container(Container::Tabs(_)))));
        assert_eq!(t.tiles.len(), 3);
    }
}
