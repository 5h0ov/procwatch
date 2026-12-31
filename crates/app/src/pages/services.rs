//! Services: every background service with its status, startup type and hosting process, with
//! search, sorting and start / stop / restart. Read on a background thread, only while this page
//! is open (the first read takes about half a second).
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::actions::ActionError;
use procwatch_core::services::{Service, ServiceState};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(2);
const SORT: crate::widgets::columns::SortState = crate::widgets::columns::SortState { col: 0, asc: true };

#[derive(Clone, Copy)]
enum Op {
    Start,
    Stop,
    Restart,
}

impl Op {
    fn verb(&self) -> &'static str {
        match self {
            Op::Start => "start",
            Op::Stop => "stop",
            Op::Restart => "restart",
        }
    }
}

#[derive(Default)]
struct Shared {
    /// A finished start/stop/restart that failed: shown once.
    error: Option<String>,
    /// Services with an action still running (restart can take seconds).
    busy: Vec<String>,
}

pub struct ServicesPage {
    list: Loader<Result<Vec<Service>, ActionError>>,
    shared: Arc<Mutex<Shared>>,
    search: String,
    caps: procwatch_core::services::ServiceCapabilities,
    /// A failed action's message, until dismissed.
    error: Option<String>,
}

impl Default for ServicesPage {
    fn default() -> Self {
        Self {
            list: Default::default(),
            shared: Default::default(),
            search: String::new(),
            caps: procwatch_platform::service_manager().capabilities(),
            error: None,
        }
    }
}

impl ServicesPage {
    /// Stops the background reader; call when another page is showing.
    pub fn leave(&mut self) {
        self.list.leave();
    }

    fn run(&self, name: String, display: String, op: Op) {
        let (shared, reload) = (self.shared.clone(), self.list.reload());
        shared.lock().unwrap().busy.push(name.clone());
        std::thread::spawn(move || {
            let m = procwatch_platform::service_manager();
            use procwatch_core::elevated::ElevatedAction as E;
            let (r, elevated) = match op {
                Op::Start => (m.start(&name), E::ServiceStart(name.clone())),
                Op::Stop => (m.stop(&name), E::ServiceStop(name.clone())),
                Op::Restart => (m.restart(&name), E::ServiceRestart(name.clone())),
            };
            // Needs administrator rights: ask now (the OS's permission prompt) rather than make the user restart.
            let r = crate::elevate::or_elevate(r, elevated);
            let mut s = shared.lock().unwrap();
            s.busy.retain(|b| b != &name);
            match r {
                Ok(()) | Err(ActionError::Cancelled) => {}
                Err(e) => s.error = Some(format!("Couldn't {} {display}. {e}", op.verb())),
            }
            reload.request();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        self.list.ensure(ui.ctx(), "procwatch-services", REFRESH, || {
            let mut m = procwatch_platform::service_manager();
            move || m.list()
        });
        let list = self.list.get();
        let (busy, error) = {
            let mut s = self.shared.lock().unwrap();
            (s.busy.clone(), s.error.take())
        };
        if let Some(e) = error {
            self.error = Some(e);
        }

        ui.horizontal(|ui| {
            text::title(ui, "Services", p);
            ui.add_space(16.0);
            crate::widgets::search::search(ui, &mut self.search, "Search services", 220.0, p);
            if self.caps.open_manager {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.caps.control && !procwatch_platform::caps().elevated {
                        crate::pages::settings::restart_as_admin_button(ui, "services");
                    }
                    if crate::widgets::access::button(ui, "Open Services").clicked() {
                        let _ = procwatch_platform::service_manager().open_manager();
                    }
                });
            }
        });
        ui.add_space(8.0);

        let services = match list {
            None => {
                text::busy(ui, "Reading services…", p);
                return;
            }
            Some(Err(ActionError::Unsupported)) => {
                crate::widgets::text::unsupported(ui, "Services", p);
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Couldn't read services. {e}")).color(p.muted));
                return;
            }
            Some(Ok(l)) => l,
        };

        let q = self.search.to_lowercase();
        let mut rows: Vec<&Service> = services
            .iter()
            .filter(|s| {
                q.is_empty()
                    || s.display_name.to_lowercase().contains(&q)
                    || s.name.to_lowercase().contains(&q)
                    || s.description.as_deref().is_some_and(|d| d.to_lowercase().contains(&q))
            })
            .collect();
        use crate::widgets::columns::{by, text_key};
        // By name A→Z by default; ties by name.
        let sort = crate::widgets::columns::sort("services", SORT);
        let asc = sort.asc;
        rows.sort_by(|a, b| {
            match sort.col {
                0 => by(text_key(&a.display_name), text_key(&b.display_name), asc),
                1 => by(text_key(&a.name), text_key(&b.name), asc),
                2 => by(Some(a.state), Some(b.state), asc),
                3 => by(Some(a.start_type), Some(b.start_type), asc),
                // Stopped services have no PID: last either way.
                4 => by(a.pid, b.pid, asc),
                _ => by(a.description.as_deref().and_then(text_key), b.description.as_deref().and_then(text_key), asc),
            }
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
        });
        let running = services.iter().filter(|s| s.state == ServiceState::Running).count();
        text::hint(ui, format!("{} services, {running} running", services.len()), p);
        ui.add_space(4.0);

        self.table(ui, &rows, &busy, sort, p);
        self.error_modal(ui.ctx(), p);
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        rows: &[&Service],
        busy: &[String],
        sort: crate::widgets::columns::SortState,
        p: Palette,
    ) {
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        let mut action: Vec<(String, String, Op)> = Vec::new();
        let cols = [
            columns::Col::text("Name", Column::initial(240.0).at_least(120.0).clip(true)),
            columns::Col::text("Service", Column::initial(150.0).at_least(80.0).clip(true)),
            columns::Col::text("Status", Column::initial(80.0).at_least(64.0)),
            columns::Col::text("Startup", Column::initial(140.0).at_least(80.0)),
            columns::Col::num("PID", Column::initial(64.0).at_least(48.0)),
            columns::Col::text("Description", Column::remainder().at_least(120.0).clip(true)),
        ];
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let s = rows[r];
            let dim = if s.state == ServiceState::Running { p.text } else { p.muted };
            let (t, color) = match c {
                0 => (s.display_name.as_str(), p.text),
                1 => (s.name.as_str(), p.muted),
                2 if busy.contains(&s.name) => {
                    crate::widgets::text::spinner(ui, p);
                    return;
                }
                2 => (s.state.label(), dim),
                3 => (s.start_type.map_or("", |t| t.label()), p.muted),
                4 => {
                    ui.label(RichText::new(s.pid.map(|p| p.to_string()).unwrap_or_default()).color(p.muted));
                    return;
                }
                _ => (s.description.as_deref().unwrap_or(""), p.muted),
            };
            columns::text(ui, RichText::new(t).color(color));
        };
        // No row tooltip: a cut-off description shows in full when hovered (see columns::table).
        let id = |r: usize| egui::Id::unique(&rows[r].name);
        let on_row = |r: usize, resp: egui::Response| {
            let s = rows[r];
            // The right-clicked service, or every selected one when it's among them.
            let targets: Vec<&Service> =
                columns::targets(&resp.ctx, "services", r, rows.len(), &id).into_iter().map(|i| rows[i]).collect();
            let free: Vec<&Service> = targets.iter().copied().filter(|t| !busy.contains(&t.name)).collect();
            let many = targets.len() > 1;
            crate::widgets::keys::row_menu(&resp, |ui| {
                if many {
                    ui.label(RichText::new(format!("{} services selected", targets.len())).weak());
                    ui.separator();
                }
                let with = |state: ServiceState| free.iter().filter(|t| t.state == state).count();
                let (stopped, running) = (with(ServiceState::Stopped), with(ServiceState::Running));
                let label = |verb: &str, n: usize| if many { format!("{verb} ({n})") } else { verb.to_string() };
                if self.caps.control && !free.is_empty() {
                    let mut pick = |state: ServiceState, op: Op| {
                        for t in free.iter().filter(|t| t.state == state) {
                            action.push((t.name.clone(), t.display_name.clone(), op));
                        }
                    };
                    if stopped > 0 && crate::widgets::access::button(ui, &label("Start", stopped)).clicked() {
                        pick(ServiceState::Stopped, Op::Start);
                    }
                    if running > 0 {
                        if crate::widgets::access::button(ui, &label("Stop", running)).clicked() {
                            pick(ServiceState::Running, Op::Stop);
                        }
                        if crate::widgets::access::button(ui, &label("Restart", running)).clicked() {
                            pick(ServiceState::Running, Op::Restart);
                        }
                    }
                    ui.separator();
                }
                if many {
                    let names = |f: fn(&Service) -> &str| targets.iter().map(|t| f(t)).collect::<Vec<_>>().join("\n");
                    crate::widgets::menu::copy_menu(
                        ui,
                        &[("Names", names(|t| &t.display_name)), ("Service names", names(|t| &t.name))],
                    );
                    return;
                }
                if self.caps.open_manager && crate::widgets::access::button(ui, "Open Services").clicked() {
                    let _ = procwatch_platform::service_manager().open_manager();
                }
                if crate::widgets::access::button(ui, "Search online").clicked() {
                    let url = format!(
                        "https://www.bing.com/search?q={}",
                        crate::actions_ui::url_encode(&format!("{} service", s.display_name))
                    );
                    let _ = procwatch_platform::process_control().open_url(&url);
                }
                crate::widgets::menu::copy_menu(
                    ui,
                    &[("Name", s.display_name.clone()), ("Service name", s.name.clone())],
                );
            });
        };
        columns::Table::new("services", &cols).striped(false).row_height(26.0).keyboard(&id).show(
            ui,
            sort,
            p,
            rows.len(),
            cell,
            on_row,
        );
        for (name, display, op) in action {
            self.run(name, display, op);
        }
    }

    fn error_modal(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(msg) = self.error.clone() else { return };
        if crate::widgets::dialog::notice(ctx, "service-error", p, None, &msg, None).is_some() {
            self.error = None;
        }
    }
}
