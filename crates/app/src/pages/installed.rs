//! Installed apps: name, publisher, version, install date and size, sortable and searchable, with
//! Uninstall (runs the app's own uninstaller, or has the system remove its package, after asking).
//! Read while the page is open.
use crate::format;
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::actions::ActionError;
use procwatch_core::installed::{InstalledApp, Uninstall};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Uninstallers finish on their own time; re-read the list this often while the page is open.
const REFRESH: Duration = Duration::from_secs(10);
const SORT: crate::widgets::columns::SortState = crate::widgets::columns::SortState { col: 0, asc: true };

#[derive(Default)]
struct Shared {
    message: Option<String>,
    /// Names of the packages being removed.
    removing: Vec<String>,
}

#[derive(Default)]
pub struct InstalledPage {
    list: Loader<Result<Vec<InstalledApp>, ActionError>>,
    search: String,
    confirm: Option<InstalledApp>,
    shared: Arc<Mutex<Shared>>,
}

impl InstalledPage {
    pub fn leave(&mut self) {
        self.list.leave();
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        self.list.ensure(ui.ctx(), "procwatch-installed", REFRESH, || {
            let mut src = procwatch_platform::installed_source();
            move || src.list()
        });
        ui.horizontal(|ui| {
            text::title(ui, "Installed apps", p);
            ui.add_space(16.0);
            crate::widgets::search::search(ui, &mut self.search, "Search apps", 220.0, p);
        });
        ui.add_space(8.0);
        let apps = match self.list.get() {
            None => {
                text::busy(ui, "Reading installed apps…", p);
                return;
            }
            Some(Err(ActionError::Unsupported)) => {
                crate::widgets::text::unsupported(ui, "Installed apps", p);
                return;
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Couldn't read installed apps. {e}")).color(p.muted));
                return;
            }
            Some(Ok(l)) => l,
        };
        let q = self.search.to_lowercase();
        let mut rows: Vec<&InstalledApp> = apps
            .iter()
            .filter(|a| {
                q.is_empty()
                    || a.name.to_lowercase().contains(&q)
                    || a.publisher.as_deref().is_some_and(|x| x.to_lowercase().contains(&q))
            })
            .collect();
        use crate::widgets::columns::{by, text_key, version_key};
        // Name A→Z by default; ties by name. Missing publishers, dates and sizes go last.
        let sort = crate::widgets::columns::sort("installed", SORT);
        let asc = sort.asc;
        rows.sort_by(|a, b| {
            match sort.col {
                0 => by(text_key(&a.name), text_key(&b.name), asc),
                1 => by(a.publisher.as_deref().and_then(text_key), b.publisher.as_deref().and_then(text_key), asc),
                2 => by(a.version.as_deref().and_then(version_key), b.version.as_deref().and_then(version_key), asc),
                // YYYY-MM-DD, so text order is date order.
                3 => {
                    by(a.install_date.as_deref().and_then(text_key), b.install_date.as_deref().and_then(text_key), asc)
                }
                4 => by(a.size_bytes, b.size_bytes, asc),
                _ => by(text_key(a.scope.label()), text_key(b.scope.label()), asc),
            }
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let total: u64 = apps.iter().filter_map(|a| a.size_bytes).sum();
        ui.label(
            RichText::new(format!("{} apps, {} as reported by their installers", apps.len(), format::gigabytes(total)))
                .size(12.0)
                .color(p.muted),
        );
        let removing = self.shared.lock().unwrap().removing.join(", ");
        if !removing.is_empty() {
            text::busy(ui, &format!("Removing {removing}…"), p);
        }
        ui.add_space(4.0);
        self.table(ui, &rows, sort, p);
        self.modals(ui.ctx(), p);
    }

    fn table(&mut self, ui: &mut Ui, rows: &[&InstalledApp], sort: crate::widgets::columns::SortState, p: Palette) {
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        let mut uninstall = None;
        let cols = [
            columns::Col::text("Name", Column::remainder().at_least(140.0).clip(true)),
            columns::Col::text("Publisher", Column::initial(220.0).at_least(100.0).clip(true)),
            columns::Col::text("Version", Column::initial(130.0).at_least(70.0).clip(true)),
            columns::Col::num("Installed", Column::initial(100.0).at_least(80.0)),
            columns::Col::num("Size", Column::initial(90.0).at_least(70.0)),
            columns::Col::text("For", Column::initial(100.0).at_least(70.0)),
        ];
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let a = rows[r];
            let (t, color) = match c {
                0 => return crate::widgets::icons::cell(ui, a.icon.as_deref(), RichText::new(&a.name).color(p.text)),
                1 => (a.publisher.as_deref().unwrap_or(""), p.muted),
                2 => (a.version.as_deref().unwrap_or(""), p.muted),
                3 => (a.install_date.as_deref().unwrap_or(""), p.muted),
                4 => {
                    ui.label(RichText::new(a.size_bytes.map(format::gigabytes).unwrap_or_default()).color(p.muted));
                    return;
                }
                _ => (a.scope.label(), p.muted),
            };
            columns::text(ui, RichText::new(t).color(color));
        };
        let id = |r: usize| egui::Id::unique((&rows[r].name, &rows[r].version));
        let on_row = |r: usize, resp: egui::Response| {
            let a = rows[r];
            let targets = columns::targets(&resp.ctx, "installed", r, rows.len(), &id);
            crate::widgets::keys::row_menu(&resp, |ui| {
                // Uninstallers open their own windows, one app at a time: several selected get Copy.
                if targets.len() > 1 {
                    ui.label(RichText::new(format!("{} apps selected", targets.len())).weak());
                    ui.separator();
                    let names = targets.iter().map(|&i| rows[i].name.as_str()).collect::<Vec<_>>().join("\n");
                    crate::widgets::menu::copy_menu(ui, &[("Names", names)]);
                    return;
                }
                if a.uninstall.is_some() && crate::widgets::access::button(ui, "Uninstall").clicked() {
                    uninstall = Some(a.clone());
                }
                if crate::widgets::access::button(ui, "Search online").clicked() {
                    let url = format!("https://www.bing.com/search?q={}", crate::actions_ui::url_encode(&a.name));
                    let _ = procwatch_platform::process_control().open_url(&url);
                }
                crate::widgets::menu::copy_menu(ui, &[("Name", a.name.clone())]);
            });
        };
        columns::Table::new("installed", &cols).keyboard(&id).show(ui, sort, p, rows.len(), cell, on_row);
        if uninstall.is_some() {
            self.confirm = uninstall;
        }
    }

    /// Off the UI thread: a permission prompt blocks until it's answered, and removing a package takes
    /// a few seconds.
    fn uninstall(&self, app: InstalledApp, ctx: &egui::Context) {
        let (shared, reload, ctx) = (self.shared.clone(), self.list.reload(), ctx.clone());
        // An uninstaller shows its own progress.
        let package = matches!(app.uninstall, Some(Uninstall::Package(_)));
        if package {
            shared.lock().unwrap().removing.push(app.name.clone());
        }
        std::thread::spawn(move || {
            let r = procwatch_platform::installed_source().uninstall(&app);
            let mut s = shared.lock().unwrap();
            if let Some(i) = s.removing.iter().position(|n| package && *n == app.name) {
                s.removing.remove(i);
            }
            match r {
                Ok(()) | Err(ActionError::Cancelled) => {}
                Err(e) => s.message = Some(format!("Couldn't uninstall {}. {e}", app.name)),
            }
            reload.request();
            ctx.request_repaint();
        });
    }

    fn modals(&mut self, ctx: &egui::Context, p: Palette) {
        if let Some(app) = self.confirm.clone() {
            let what = match app.uninstall {
                Some(Uninstall::Package(_)) => "It's removed right away, with its settings and data.",
                _ => "Its own uninstaller will open.",
            };
            let decided = crate::widgets::dialog::confirm(
                ctx,
                "uninstall-confirm",
                p,
                &format!("Uninstall {}?", app.name),
                what,
                "Uninstall",
                None,
            );
            if let Some(go) = decided {
                self.confirm = None;
                if go {
                    self.uninstall(app, ctx);
                }
            }
        }
        let message = self.shared.lock().unwrap().message.clone();
        if let Some(msg) = message {
            if crate::widgets::dialog::notice(ctx, "installed-message", p, None, &msg, None).is_some() {
                self.shared.lock().unwrap().message = None;
            }
        }
    }
}
