//! Which page is drawn for each sidebar entry, which background readers run while their page is
//! open, and the page names `--open` accepts.
use super::App;
use crate::pages;
use crate::sidebar::{Page, Tool};
use crate::theme::Palette;
use procwatch_core::model::Snapshot;

impl App {
    /// Stops readers that run only while their page is open, and loads vendor GPU libraries only
    /// while a page shows their numbers.
    pub(super) fn leave_other_pages(&mut self) {
        if self.page != Page::Tool(Tool::Services) {
            self.services.leave();
        }
        if self.page != Page::Tool(Tool::StartupApps) {
            self.startup.leave();
        }
        if self.page != Page::Tool(Tool::InstalledApps) {
            self.installed.leave();
        }
        if self.page != Page::Tool(Tool::Connections) {
            self.connections.leave();
        }
        if self.page != Page::Tool(Tool::Users) {
            self.users.leave();
        }
        if self.page != Page::Tool(Tool::DiskSpace) {
            self.diskspace.leave();
        }
        if self.page != Page::Tool(Tool::Drivers) {
            self.drivers.leave();
        }
        procwatch_platform::want_vendor_extras(matches!(
            self.page,
            Page::Gpu(_) | Page::Tool(Tool::Sensors | Tool::Power)
        ));
        // Fans are a firmware query, not a big library: the CPU page can have them alone.
        procwatch_platform::want_fans(matches!(self.page, Page::Cpu | Page::Gpu(_) | Page::Tool(Tool::Sensors)));
    }

    /// Draws the current page.
    pub(super) fn show_page(&mut self, ui: &mut egui::Ui, snap: &Snapshot, p: Palette) {
        match self.page.clone() {
            Page::Settings => {
                let before = self.settings.clone();
                match pages::settings::show(ui, &mut self.settings, p) {
                    Some(pages::settings::Reset::Layout) => self.reset_layouts(),
                    Some(pages::settings::Reset::All) => self.reset_all(),
                    None => {}
                }
                if self.settings != before {
                    self.save_settings();
                }
            }
            Page::Overview => {
                let (action, save) =
                    self.collector.with_history(|h| self.overview.ui(ui, snap, h, &mut self.settings, p));
                if !action.is_empty() {
                    self.actions.ask_end = self.settings.confirm_end_task;
                    self.actions.request_all(ui.ctx(), snap, action);
                }
                if save {
                    self.save_settings();
                }
            }
            Page::Tool(Tool::Sensors) => {
                let saved = self.settings.layouts.get(pages::sensors::LAYOUT_KEY).cloned();
                if self.collector.with_history(|h| self.sensors.ui(ui, saved.as_deref(), snap, h, p)) {
                    if let Some(j) = self.sensors.json() {
                        self.settings.layouts.insert(pages::sensors::LAYOUT_KEY.into(), j);
                    }
                    self.save_settings();
                }
            }
            Page::Tool(Tool::Power) => {
                let saved = self.settings.layouts.get(pages::power::LAYOUT_KEY).cloned();
                let books = self.books.clone();
                let books = books.lock().unwrap();
                if self.collector.with_history(|h| self.power.ui(ui, saved.as_deref(), snap, h, &books.energy, p)) {
                    if let Some(j) = self.power.json() {
                        self.settings.layouts.insert(pages::power::LAYOUT_KEY.into(), j);
                    }
                    self.save_settings();
                }
            }
            Page::Tool(Tool::Services) => self.services.ui(ui, p),
            Page::Tool(Tool::StartupApps) => self.startup.ui(ui, p),
            Page::Tool(Tool::Users) => self.users.ui(ui, snap, p),
            Page::Tool(Tool::Connections) => self.connections.ui(ui, snap, p),
            Page::Tool(Tool::InstalledApps) => self.installed.ui(ui, p),
            Page::Tool(Tool::Drivers) => self.drivers.ui(ui, p),
            Page::Tool(Tool::DiskSpace) => self.diskspace.ui(ui, p),
            Page::Tool(Tool::AppHistory) => {
                let books = self.books.lock().unwrap();
                self.apphistory_page.ui(ui, &books.history, &books.today, p)
            }
            Page::Tool(Tool::Benchmark) => self.benchmark.ui(ui, snap, p),
            Page::Tool(Tool::Recorder) => self.recorder.ui(ui, &self.books, self.settings.refresh_ms, p),
            hw => {
                let Some(key) = pages::hw::layout_key(&hw) else { return };
                let hybrid = snap.hardware.cpu.is_hybrid();
                let saved = self.settings.layouts.get(key).cloned();
                let board = self.boards.entry(key).or_insert_with(|| pages::hw::load(key, saved.as_deref(), hybrid));
                if self.collector.with_history(|h| pages::hw::show(ui, &hw, board, snap, h, p)) {
                    if let Some(j) = board.json() {
                        self.settings.layouts.insert(key.into(), j);
                    }
                    self.save_settings();
                }
            }
        }
    }

    /// "Reset layout": every board (Overview, hardware pages, Sensors, Power), table column order and
    /// widths, and which columns the process list shows.
    fn reset_layouts(&mut self) {
        self.settings.columns = procwatch_core::settings::Settings::default().columns;
        self.overview.reset();
        self.boards.clear();
        self.sensors.reset();
        self.power.reset();
        self.settings.layouts.clear();
        crate::widgets::columns::reset();
        self.settings.layout_json = None;
    }

    /// "Reset all settings": every option back to its default, layouts too. Kept: the window's size
    /// and place (not something the user set in Settings), and what procwatch learned about this
    /// PC (fans' top speeds). Data files (app history, recordings) are untouched.
    fn reset_all(&mut self) {
        let old = std::mem::take(&mut self.settings);
        self.reset_layouts();
        self.settings.window_size = old.window_size;
        self.settings.window_pos = old.window_pos;
        self.settings.window_maximized = old.window_maximized;
        self.settings.fan_tops = old.fan_tops;
        // History is promised to stay, and a shorter limit would delete the days past it.
        self.settings.history_days = old.history_days;
        // Settings that live outside the file follow: stop starting at sign-in if it did.
        if old.start_with_os {
            let _ = procwatch_platform::set_autostart(false, false);
        }
        crate::format::set_units(&self.settings.units);
    }

    /// On exit: every board's and table's current layout into the settings.
    pub(super) fn store_layouts(&mut self) {
        self.overview.store(&mut self.settings);
        if let Some(j) = self.sensors.json() {
            self.settings.layouts.insert(pages::sensors::LAYOUT_KEY.into(), j);
        }
        if let Some(j) = self.power.json() {
            self.settings.layouts.insert(pages::power::LAYOUT_KEY.into(), j);
        }
        for (key, board) in &self.boards {
            if let Some(j) = board.json() {
                self.settings.layouts.insert((*key).into(), j);
            }
        }
        crate::widgets::columns::store(&mut self.settings.layouts);
        self.settings.fan_tops = crate::widgets::gauge::fan_tops();
    }
}

/// Resolves an `--open` name against the hardware present. A page the sidebar hides here gives
/// `None`, so the app stays on Overview.
pub(super) fn page_named(name: &str, snap: &Snapshot) -> Option<Page> {
    let hw = &snap.hardware;
    let page = match name {
        "overview" => Page::Overview,
        "cpu" => Page::Cpu,
        "memory" => Page::Memory,
        "battery" => Page::Battery,
        "settings" => Page::Settings,
        "sensors" => Page::Tool(Tool::Sensors),
        "power" => Page::Tool(Tool::Power),
        "services" => Page::Tool(Tool::Services),
        "startup" => Page::Tool(Tool::StartupApps),
        "users" => Page::Tool(Tool::Users),
        "connections" => Page::Tool(Tool::Connections),
        "installed" => Page::Tool(Tool::InstalledApps),
        "drivers" => Page::Tool(Tool::Drivers),
        "diskspace" => Page::Tool(Tool::DiskSpace),
        "apphistory" => Page::Tool(Tool::AppHistory),
        "benchmark" => Page::Tool(Tool::Benchmark),
        "recorder" => Page::Tool(Tool::Recorder),
        n if n.starts_with("gpu") => Page::Gpu(hw.gpus.iter().find(|g| format!("gpu{}", g.index) == n)?.id.clone()),
        n if n.starts_with("disk") => Page::Disk(hw.disks.iter().find(|d| d.id == n)?.id.clone()),
        n if n.starts_with("nic") => Page::Nic(hw.nics.get(n[3..].parse::<usize>().ok()?)?.id.clone()),
        _ => return None,
    };
    page.available(snap).then_some(page)
}
