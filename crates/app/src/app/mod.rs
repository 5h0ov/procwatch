//! Top-level app: owns settings and the collector, and each frame draws the title bar, sidebar and
//! current page. The parts live beside this file:
//! - `routes.rs`: which page draws what, page-only readers, `--open` names
//! - `window.rs`: window sizing, the blur behind it, tray and close-to-tray
//! - `books.rs`: bookkeeping fed by the collector thread (energy, app history, Recorder)
//! - `debug.rs`: `--debug-frames` and `--measure-startup`
mod books;
pub(crate) mod debug;
mod routes;
mod window;

pub use books::Books;

use crate::actions_ui::ActionUi;
use crate::pages;
use crate::pages::overview::Overview;
use crate::sidebar::{self, Page};
use crate::{format, theme};
use procwatch_core::collector::Collector;
use procwatch_core::settings::{self, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct App {
    pub settings: Settings,
    settings_path: PathBuf,
    pub collector: Collector,
    interval_ms: Arc<AtomicU64>,
    page: Page,
    nav: crate::nav::History,
    /// Theme, accent, opacity bits, backdrop and dark mode last applied.
    applied_theme: Option<(settings::Theme, settings::ThemePreset, [u8; 3], u32, settings::Backdrop, bool)>,
    /// Whether the window can be see-through (`Setup::see_through`); if not, it's always solid.
    see_through: bool,
    /// Turning the blur off waits one frame, until the opaque frame is on screen; otherwise the
    /// window shows through, clear, for a moment.
    backdrop_off_pending: bool,
    overview: Overview,
    /// Hardware page boards, created when a page is first opened. Keyed by `pages::hw::layout_key`.
    boards: std::collections::HashMap<&'static str, crate::widgets::board::Board<pages::hw::HwPane>>,
    sensors: pages::sensors::SensorsPage,
    power: pages::power::PowerPage,
    services: pages::services::ServicesPage,
    startup: pages::startup::StartupPage,
    users: pages::users::UsersPage,
    connections: pages::connections::ConnectionsPage,
    installed: pages::installed::InstalledPage,
    drivers: pages::drivers::DriversPage,
    diskspace: pages::diskspace::DiskSpacePage,
    apphistory_page: pages::apphistory::AppHistoryPage,
    benchmark: pages::benchmark::BenchmarkPage,
    recorder: pages::recorder::RecorderPage,
    /// Fed by the collector thread for every snapshot (see `books.rs`).
    books: Arc<Mutex<Books>>,
    /// The tray icon while "close to tray" is on.
    tray: Option<procwatch_platform::tray::Tray>,
    /// The main window's handle, for the tray to show it while egui is idle (hidden).
    hwnd: Arc<AtomicIsize>,
    /// Exit chosen in the tray: let the close go through instead of hiding.
    quitting: Arc<AtomicBool>,
    actions: ActionUi,
    started: std::time::Instant,
    measure: Option<PathBuf>,
    first_frame_ms: Option<f64>,
    debug_frames: Option<(PathBuf, debug::FrameStats)>,
    window_shown: bool,
    /// `--open <page>`: page to switch to once hardware has been listed.
    open: Option<String>,
    minimized: bool,
}

/// Command-line options that affect startup.
pub struct Launch {
    pub started: std::time::Instant,
    /// `--measure-startup <file>`
    pub measure: Option<PathBuf>,
    /// `--debug-frames <file>`
    pub debug_frames: Option<PathBuf>,
    /// `--open <page>` (see `routes::page_named`), or `--open diskspace=<folder>` to scan it too
    pub open: Option<String>,
    /// `--minimized`: started at sign-in; open minimised.
    pub minimized: bool,
}

impl App {
    pub fn new(
        window: procwatch_window::Setup,
        mut settings: Settings,
        settings_path: PathBuf,
        launch: Launch,
    ) -> Self {
        let Launch { started, measure, debug_frames, open, minimized } = launch;
        theme::install_fonts(&window.ctx);
        crate::updater::opened(&mut settings.seen_version);
        let data_dir = settings_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let interval_ms = Arc::new(AtomicU64::new(settings.refresh_ms));
        let books = Arc::new(Mutex::new(Books::load(&data_dir.join("history"), settings.history_days)));
        let hwnd: Arc<AtomicIsize> = Default::default();
        let collector = spawn_collector(&window.ctx, &settings, interval_ms.clone(), books.clone(), hwnd.clone());
        crate::widgets::columns::load(&settings.layouts);
        crate::widgets::gauge::load_fan_tops(&settings.fan_tops);
        Self {
            overview: Overview::new(&settings),
            benchmark: pages::benchmark::BenchmarkPage::new(&data_dir),
            recorder: pages::recorder::RecorderPage::new(&data_dir),
            settings,
            settings_path,
            collector,
            interval_ms,
            page: Page::Overview,
            nav: Default::default(),
            applied_theme: None,
            see_through: window.see_through,
            backdrop_off_pending: false,
            boards: Default::default(),
            sensors: Default::default(),
            power: Default::default(),
            services: Default::default(),
            startup: Default::default(),
            users: Default::default(),
            connections: Default::default(),
            installed: Default::default(),
            drivers: Default::default(),
            diskspace: Default::default(),
            apphistory_page: Default::default(),
            books,
            tray: None,
            hwnd,
            quitting: Default::default(),
            actions: ActionUi::new(),
            started,
            measure,
            first_frame_ms: None,
            debug_frames: debug_frames.map(|p| (p, debug::FrameStats::default())),
            window_shown: false,
            open,
            minimized,
        }
    }

    pub fn save_settings(&self) {
        // `pw tui` owns the terminal section and may have changed it while this window was open:
        // keep what's on disk rather than writing back the copy loaded at start-up.
        let mut s = self.settings.clone();
        s.terminal = settings::load(&self.settings_path).terminal;
        if let Err(e) = settings::save(&self.settings_path, &s) {
            eprintln!("procwatch: could not save settings: {e}");
        }
    }

    /// The chosen background, or a solid one where the window can't be see-through.
    fn backdrop(&self) -> settings::Backdrop {
        if self.see_through {
            self.settings.backdrop
        } else {
            settings::Backdrop::Off
        }
    }

    /// Applies theme and backdrop when they change. Turning the blur off waits a frame (see
    /// `backdrop_off_pending`).
    fn apply_theme(&mut self, ui: &egui::Ui, hwnd: isize) {
        let backdrop = self.backdrop();
        let dark = ui.visuals().dark_mode;
        // With the backdrop off the background is always solid, whatever the slider says.
        let opacity = if backdrop == settings::Backdrop::Off { 1.0 } else { self.settings.opacity };
        let wanted =
            (self.settings.theme, self.settings.preset, self.settings.accent, opacity.to_bits(), backdrop, dark);
        if std::mem::take(&mut self.backdrop_off_pending) {
            window::apply_backdrop(hwnd, backdrop, dark);
        }
        if self.applied_theme != Some(wanted) {
            theme::apply(ui.ctx(), wanted.0, wanted.1, wanted.2, opacity, wanted.4);
            // The OS blur only depends on its kind and light/dark, not on the transparency slider or
            // the colours (procwatch draws those itself). Asked again only when one of those two
            // changes: re-applying it on every step of a slider drag sent the compositor and the
            // graphics driver dozens of requests a second, and one PC blue-screened (a driver bug,
            // but one this storm of calls set off).
            let backdrop_changed = self.applied_theme.is_none_or(|a| (a.4, a.5) != (backdrop, dark));
            if backdrop == settings::Backdrop::Off && self.applied_theme.is_some() {
                if backdrop_changed {
                    self.backdrop_off_pending = true;
                    ui.ctx().request_repaint();
                }
            } else if backdrop_changed {
                window::apply_backdrop(hwnd, backdrop, dark);
            }
            self.applied_theme = Some(wanted);
        }
    }
}

/// Starts the collector. Each snapshot feeds the books and the tray tip, and asks for one frame
/// unless the window is minimised or in the tray.
fn spawn_collector(
    ctx: &egui::Context,
    settings: &Settings,
    interval_ms: Arc<AtomicU64>,
    books: Arc<Mutex<Books>>,
    hwnd: Arc<AtomicIsize>,
) -> Collector {
    let cpu_idle_w = settings.cpu_idle_w;
    let ctx = ctx.clone();
    Collector::spawn(
        move || procwatch_core::collector::Sources {
            processes: procwatch_platform::process_source(),
            system: procwatch_platform::system_source(),
            power: procwatch_platform::power_source(),
            hardware: procwatch_platform::hardware_source(),
            cpu_idle_w,
        },
        interval_ms,
        Box::new(move |s| {
            books.lock().unwrap().add(s);
            procwatch_platform::tray::set_tip(&window::tray_tip(s));
            // Minimised or in the tray: keep counting, but don't draw. Showing it again repaints.
            let h = hwnd.load(Ordering::Relaxed);
            let showing = h == 0 || procwatch_platform::window_showing(h);
            // Hidden: readings only pages show are taken less often (see `set_watched`).
            procwatch_platform::set_watched(showing);
            crate::widgets::loader::set_showing(showing);
            if showing {
                // A 1 ms delay, not "now": egui answers every immediate request with two frames
                // (to let layouts settle), which doubled the cost of each data update. A delayed
                // request is one frame; anything that needs another asks for it itself.
                ctx.request_repaint_after(std::time::Duration::from_millis(1));
            }
        }),
    )
}

impl procwatch_window::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, hwnd: isize) {
        let frame_start = std::time::Instant::now();
        // Before any widget: an access key pressed now clicks its control in this frame.
        crate::widgets::access::begin(ui.ctx());
        // Drawing means the window is back: full readings from the next tick, not the one after.
        procwatch_platform::set_watched(true);
        crate::widgets::loader::set_showing(true);
        self.apply_theme(ui, hwnd);
        self.tray_and_close(ui.ctx(), hwnd);
        self.interval_ms.store(self.settings.refresh_ms, Ordering::Relaxed);
        format::set_units(&self.settings.units);
        crate::widgets::chart::set_slot_secs(self.settings.refresh_ms as f32 / 1000.0);
        if !self.window_shown {
            self.fit_window(ui.ctx());
        } else {
            self.remember_window(ui.ctx());
        }

        let p = theme::current(ui, self.settings.accent);
        theme::follow_focus(ui, p);
        let snap = debug::shown_only(self.collector.snapshot());
        crate::widgets::icons::learn(&snap);
        let page_before = self.page.clone();
        if let Some(name) = &self.open {
            if !snap.hardware.cpu.cores.is_empty() {
                let (name, folder) = name.split_once('=').map_or((&**name, None), |(n, f)| (n, Some(f)));
                if let Some(page) = routes::page_named(name, &snap) {
                    self.page = page;
                    self.diskspace.first = folder.map(Into::into);
                }
                self.open = None;
            }
        }

        // The window surface is transparent, so paint the whole of it first; otherwise any gap the panels
        // don't cover (like their edges) shows the desktop through, even on Solid.
        if self.backdrop() == settings::Backdrop::Off {
            ui.painter().rect_filled(ui.ctx().content_rect(), 0.0, p.sidebar);
        }
        let grain = theme::grain_place(ui.painter());
        if procwatch_platform::caps().custom_title_bar {
            egui::Panel::top("title_bar")
                // No hard lines: they show as black strokes over a blurred or clear background.
                .show_separator_line(false)
                .resizable(false)
                .exact_size(crate::title_bar::HEIGHT)
                .frame(egui::Frame::NONE.fill(p.sidebar))
                .show(ui, |ui| {
                    if crate::title_bar::show(ui, p) {
                        self.page = Page::Settings;
                    }
                });
        }
        egui::Panel::left("sidebar")
            .show_separator_line(false)
            .resizable(false)
            .exact_size(sidebar::width(self.settings.sidebar_collapsed))
            .frame(egui::Frame::NONE.fill(p.sidebar))
            .show(ui, |ui| sidebar::show(ui, &mut self.page, &snap, &mut self.settings.sidebar_collapsed, p));
        // Ctrl+Tab / Ctrl+Shift+Tab (or Ctrl+Page Down / Up) go through the pages in sidebar order.
        if let Some(to) = sidebar::switch_keys(ui.ctx(), &self.page, &snap) {
            self.page = to;
        }
        self.leave_other_pages();
        // Page history: a normal page change is recorded; mouse back/forward and Alt+arrows move through it.
        if self.page != page_before {
            self.nav.visited(page_before);
        } else if let Some(to) = self.nav.handle_input(ui.ctx(), &self.page) {
            self.page = to;
        }

        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg).inner_margin(16.0)).show(ui, |ui| {
            // Until the first reading arrives (usually under a second; longer on a cold
            // start, while Windows loads the drivers procwatch reads from), say so: the pages
            // drawn from an empty reading claimed "Not present", "No power sensor" and 0 MB.
            if snap.system.logical_cpus == 0 {
                ui.add_space(ui.available_height() * 0.4);
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        ui.add_space((ui.available_width() - 170.0).max(0.0) / 2.0);
                        crate::widgets::text::busy(ui, "Reading the system…", p);
                    });
                });
            } else {
                self.show_page(ui, &snap, p);
            }
        });
        if let Some(place) = grain {
            theme::grain(ui.painter(), place, ui.ctx().content_rect(), p);
        }
        crate::updater::tick(ui.ctx(), self.settings.check_updates);
        crate::updater::show_notes(ui.ctx(), p);
        // The dialog's "Don't ask again" changes the setting; save it right away.
        self.actions.ask_end = self.settings.confirm_end_task;
        self.actions.show(ui.ctx(), p);
        if self.actions.ask_end != self.settings.confirm_end_task {
            self.settings.confirm_end_task = self.actions.ask_end;
            self.save_settings();
        }
        crate::widgets::keys::end(ui.ctx());
        crate::theme::focus_ring(ui.ctx(), p);
        crate::widgets::access::end(ui.ctx(), p);
        // Last, so its resize cursor wins over whatever widget is under the edge.
        if procwatch_platform::caps().custom_title_bar {
            crate::title_bar::resize_edges(ui.ctx());
        }

        if let Some(out) = &self.measure {
            debug::measure_startup(ui.ctx(), out, self.started, &mut self.first_frame_ms, !snap.processes.is_empty());
        }
        if let Some((_, st)) = &mut self.debug_frames {
            st.record(ui.ctx(), frame_start.elapsed().as_secs_f64() * 1000.0);
        }
    }

    fn on_exit(&mut self) {
        // The OS would keep the network trace running after procwatch is gone.
        procwatch_platform::stop_network_usage();
        self.books.lock().unwrap().close();
        // Keep the learned idle draw for next time, once it has had the full window to settle.
        if self.started.elapsed() >= std::time::Duration::from_secs(600) {
            if let Some(w) = self.collector.snapshot().power.idle_w {
                self.settings.cpu_idle_w = Some(w);
            }
        }
        self.store_layouts();
        self.save_settings();
        if let Some((path, st)) = &self.debug_frames {
            st.write(path);
        }
    }
}
