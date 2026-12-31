//! Startup apps: what starts with the OS, enabled or not, with a switch to change it. Uses the
//! same enabled / disabled record as Task Manager. Read on a background thread while the page is
//! open (reading each program's publisher takes up to a second).
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::actions::ActionError;
use procwatch_core::startup::StartupItem;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const REFRESH: Duration = Duration::from_secs(10);
/// Enabled first: what actually slows startup.
const SORT: crate::widgets::columns::SortState = crate::widgets::columns::SortState { col: 0, asc: false };

#[derive(Default)]
struct Shared {
    error: Option<String>,
    /// Entries being changed: place id and name.
    busy: Vec<(String, String)>,
}

#[derive(Default)]
pub struct StartupPage {
    list: Loader<Result<Vec<StartupItem>, ActionError>>,
    shared: Arc<Mutex<Shared>>,
    search: String,
    error: Option<String>,
}

/// What to call an entry: the program's own name, else the entry name without ".lnk".
fn title(s: &StartupItem) -> String {
    s.app_name.clone().unwrap_or_else(|| s.name.trim_end_matches(".lnk").to_string())
}

impl StartupPage {
    pub fn leave(&mut self) {
        self.list.leave();
    }

    /// Turns an entry on or off; machine-wide entries ask for administrator rights.
    fn toggle(&self, s: &StartupItem) {
        let (shared, reload) = (self.shared.clone(), self.list.reload());
        let (place, name, on, label) = (s.place.id.clone(), s.name.clone(), !s.enabled, title(s));
        shared.lock().unwrap().busy.push((place.clone(), name.clone()));
        std::thread::spawn(move || {
            let r = procwatch_platform::startup_manager().set_enabled(&place, &name, on);
            let r = crate::elevate::or_elevate(
                r,
                procwatch_core::elevated::ElevatedAction::StartupSet(place.clone(), name.clone(), on),
            );
            let mut sh = shared.lock().unwrap();
            sh.busy.retain(|b| !(b.0 == place && b.1 == name));
            match r {
                Ok(()) | Err(ActionError::Cancelled) => {}
                Err(e) => sh.error = Some(format!("Couldn't {} {label}. {e}", if on { "enable" } else { "disable" })),
            }
            reload.request();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        self.list.ensure(ui.ctx(), "procwatch-startup", REFRESH, || {
            let mut m = procwatch_platform::startup_manager();
            move || m.list()
        });
        let list = self.list.get();
        let busy = {
            let mut s = self.shared.lock().unwrap();
            if let Some(e) = s.error.take() {
                self.error = Some(e);
            }
            s.busy.clone()
        };
        ui.horizontal(|ui| {
            text::title(ui, "Startup apps", p);
            ui.add_space(16.0);
            crate::widgets::search::search(ui, &mut self.search, "Search startup apps", 220.0, p);
        });
        ui.add_space(8.0);
        let items = match list {
            None => {
                text::busy(ui, "Reading startup apps…", p);
                return;
            }
            Some(Err(ActionError::Unsupported)) => {
                crate::widgets::text::unsupported(ui, "Startup apps", p);
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Couldn't read startup apps. {e}")).color(p.muted));
                return;
            }
            Some(Ok(l)) => l,
        };
        let q = self.search.to_lowercase();
        let mut rows: Vec<&StartupItem> = items
            .iter()
            .filter(|s| {
                q.is_empty()
                    || title(s).to_lowercase().contains(&q)
                    || s.publisher.as_deref().is_some_and(|x| x.to_lowercase().contains(&q))
                    || s.command.to_lowercase().contains(&q)
            })
            .collect();
        // By default enabled first (what actually slows startup); ties by name.
        let sort = crate::widgets::columns::sort("startup", SORT);
        rows.sort_by(|a, b| {
            use crate::widgets::columns::{by, text_key};
            let asc = sort.asc;
            match sort.col {
                // Descending puts Enabled (true) before Disabled.
                0 => by(Some(a.enabled), Some(b.enabled), asc),
                1 => by(text_key(&title(a)), text_key(&title(b)), asc),
                2 => by(a.publisher.as_deref().and_then(text_key), b.publisher.as_deref().and_then(text_key), asc),
                3 => by(text_key(&a.place.label), text_key(&b.place.label), asc),
                _ => by(text_key(&a.command), text_key(&b.command), asc),
            }
            .then_with(|| title(a).to_lowercase().cmp(&title(b).to_lowercase()))
        });
        let on = items.iter().filter(|s| s.enabled).count();
        let os = procwatch_platform::caps().os_name;
        text::hint(ui, format!("{} apps, {on} start with {os}", items.len()), p);
        ui.add_space(4.0);
        self.table(ui, &rows, &busy, sort, p);
        self.error_modal(ui.ctx(), p);
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        rows: &[&StartupItem],
        busy: &[(String, String)],
        sort: crate::widgets::columns::SortState,
        p: Palette,
    ) {
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        // Items to switch, set from a cell (the checkbox), the row's menu and Space, so shared
        // through a RefCell.
        let toggle: std::cell::RefCell<Vec<StartupItem>> = Default::default();
        let id = |r: usize| egui::Id::unique((&rows[r].name, &rows[r].command));
        let working = |s: &StartupItem| busy.iter().any(|b| b.0 == s.place.id && b.1 == s.name);
        let cols = [
            columns::Col::text("Starts", Column::initial(90.0).at_least(80.0)).asc_first(false),
            columns::Col::text("App", Column::initial(230.0).at_least(120.0).clip(true)),
            columns::Col::text("Publisher", Column::initial(180.0).at_least(90.0).clip(true)),
            columns::Col::text("Where", Column::initial(160.0).at_least(90.0).clip(true)),
            columns::Col::text("Command", Column::remainder().at_least(140.0).clip(true)),
        ];
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let s = rows[r];
            let color = if s.enabled { p.text } else { p.muted };
            let (t, color) = match c {
                0 if working(s) => {
                    crate::widgets::text::spinner(ui, p);
                    return;
                }
                0 => {
                    let tip = if s.place.machine_wide() {
                        "For every user: asks for administrator rights."
                    } else {
                        "Only for you."
                    };
                    let label = if s.enabled { "Enabled" } else { "Disabled" };
                    if crate::widgets::controls::row_checkbox(ui, s.enabled, label, p)
                        .on_hover_text(format!("{tip}\nSpace toggles the selected row"))
                        .clicked()
                    {
                        toggle.borrow_mut().push(s.clone());
                    }
                    return;
                }
                1 => {
                    return crate::widgets::icons::cell(
                        ui,
                        s.icon.as_deref().or(s.program.as_deref()),
                        RichText::new(title(s)).color(color),
                    )
                }
                2 => (s.publisher.clone().unwrap_or_default(), p.muted),
                3 => (s.place.label.clone(), p.muted),
                _ if s.program.is_none() => (format!("File not found: {}", s.command), p.muted),
                _ => (s.command.clone(), p.muted),
            };
            columns::text(ui, RichText::new(t).color(color));
        };
        // No row tooltip: a cut-off command shows in full when hovered (see columns::table).
        let on_row = |r: usize, resp: egui::Response| {
            let s = rows[r];
            let targets: Vec<&StartupItem> =
                columns::targets(&resp.ctx, "startup", r, rows.len(), &id).into_iter().map(|i| rows[i]).collect();
            let many = targets.len() > 1;
            crate::widgets::keys::row_menu(&resp, |ui| {
                if many {
                    ui.label(RichText::new(format!("{} apps selected", targets.len())).weak());
                    ui.separator();
                    // Enable switches on the disabled ones, Disable switches off the enabled ones.
                    for (enabled, verb) in [(false, "Enable"), (true, "Disable")] {
                        let these: Vec<&StartupItem> =
                            targets.iter().copied().filter(|t| t.enabled == enabled && !working(t)).collect();
                        if !these.is_empty()
                            && crate::widgets::access::button(ui, &format!("{verb} ({})", these.len())).clicked()
                        {
                            toggle.borrow_mut().extend(these.into_iter().cloned());
                        }
                    }
                    ui.separator();
                    let cmds = targets.iter().map(|t| t.command.as_str()).collect::<Vec<_>>().join("\n");
                    crate::widgets::menu::copy_menu(ui, &[("Commands", cmds)]);
                    return;
                }
                if !working(s)
                    && crate::widgets::access::button(ui, if s.enabled { "Disable" } else { "Enable" }).clicked()
                {
                    toggle.borrow_mut().push(s.clone());
                }
                ui.separator();
                let control = procwatch_platform::process_control();
                if let Some(prog) = &s.program {
                    if crate::widgets::access::button(ui, "Open file location").clicked() {
                        let _ = control.reveal(prog);
                    }
                    if control.capabilities().properties && crate::widgets::access::button(ui, "Properties").clicked() {
                        let _ = control.properties(prog);
                    }
                }
                if crate::widgets::access::button(ui, "Search online").clicked() {
                    let url = format!("https://www.bing.com/search?q={}", crate::actions_ui::url_encode(&title(s)));
                    let _ = control.open_url(&url);
                }
                crate::widgets::menu::copy_menu(ui, &[("Command", s.command.clone())]);
            });
        };
        // Space switches every selected row (each flips).
        let ctx = ui.ctx().clone();
        let space = |r: usize| {
            for i in columns::targets(&ctx, "startup", r, rows.len(), &id) {
                if !working(rows[i]) {
                    toggle.borrow_mut().push(rows[i].clone());
                }
            }
        };
        columns::Table::new("startup", &cols).row_height(28.0).keyboard(&id).on_space(&space).show(
            ui,
            sort,
            p,
            rows.len(),
            cell,
            on_row,
        );
        for s in toggle.into_inner() {
            self.toggle(&s);
        }
    }

    fn error_modal(&mut self, ctx: &egui::Context, p: Palette) {
        let Some(msg) = self.error.clone() else { return };
        if crate::widgets::dialog::notice(ctx, "startup-error", p, None, &msg, None).is_some() {
            self.error = None;
        }
    }
}
