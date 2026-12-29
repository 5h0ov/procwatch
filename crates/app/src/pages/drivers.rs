//! Drivers: every loaded kernel driver with its description, provider, version, signature and
//! file. The list appears at once; signatures (about 20 ms each) fill in from a background thread.
use crate::theme::Palette;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::drivers::Driver;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const SORT: crate::widgets::columns::SortState = crate::widgets::columns::SortState { col: 0, asc: true };

#[derive(Default)]
struct Shared {
    list: Option<Vec<Driver>>,
    /// Signature per file, filled in as checks finish. `None` = couldn't tell.
    signed: HashMap<PathBuf, Option<bool>>,
}

#[derive(Default)]
pub struct DriversPage {
    shared: Arc<Mutex<Shared>>,
    stop: Option<Arc<AtomicBool>>,
    search: String,
}

impl DriversPage {
    pub fn leave(&mut self) {
        if let Some(s) = self.stop.take() {
            s.store(true, Ordering::Relaxed);
        }
    }

    /// Reads the list once per visit, then checks signatures not yet known (they don't change
    /// while a driver is loaded, so earlier results are kept).
    fn ensure_worker(&mut self, ctx: &egui::Context) {
        if self.stop.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, flag, ctx) = (self.shared.clone(), stop.clone(), ctx.clone());
        std::thread::spawn(move || {
            let list = procwatch_platform::drivers();
            let paths: Vec<PathBuf> = list.iter().filter_map(|d| d.path.clone()).collect();
            shared.lock().unwrap().list = Some(list);
            ctx.request_repaint();
            for (i, p) in paths.into_iter().enumerate() {
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                if shared.lock().unwrap().signed.contains_key(&p) {
                    continue;
                }
                let s = procwatch_platform::driver_signed(&p);
                shared.lock().unwrap().signed.insert(p, s);
                if i % 16 == 0 {
                    ctx.request_repaint();
                }
            }
            ctx.request_repaint();
        });
        self.stop = Some(stop);
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        self.ensure_worker(ui.ctx());
        let (list, signed) = {
            let s = self.shared.lock().unwrap();
            (s.list.clone(), s.signed.clone())
        };
        ui.horizontal(|ui| {
            text::title(ui, "Drivers", p);
            ui.add_space(16.0);
            crate::widgets::search::search(ui, &mut self.search, "Search drivers", 220.0, p);
        });
        ui.add_space(8.0);
        let Some(list) = list else {
            text::busy(ui, "Reading drivers…", p);
            return;
        };
        if list.is_empty() {
            crate::widgets::text::unsupported(ui, "Drivers", p);
            return;
        }
        let sig = |d: &Driver| d.path.as_ref().and_then(|p| signed.get(p).copied());
        let q = self.search.to_lowercase();
        let mut rows: Vec<&Driver> = list
            .iter()
            .filter(|d| {
                q.is_empty()
                    || d.name.to_lowercase().contains(&q)
                    || d.description.as_deref().is_some_and(|x| x.to_lowercase().contains(&q))
                    || d.provider.as_deref().is_some_and(|x| x.to_lowercase().contains(&q))
            })
            .collect();
        use crate::widgets::columns::{by, text_key, version_key};
        // Name A→Z by default; ties by name. Missing values go last.
        let sort = crate::widgets::columns::sort("drivers", SORT);
        let asc = sort.asc;
        // Signed sorts as it reads: No, Unknown, Yes; still being checked counts as missing.
        let signed_key = |d: &Driver| match sig(d) {
            Some(Some(false)) => Some(0),
            Some(None) => Some(1),
            None if d.path.is_none() => Some(1),
            Some(Some(true)) => Some(2),
            None => None,
        };
        let path_key = |d: &Driver| d.path.as_ref().and_then(|x| text_key(&x.display().to_string()));
        rows.sort_by(|a, b| {
            match sort.col {
                0 => by(text_key(&a.name), text_key(&b.name), asc),
                1 => by(a.description.as_deref().and_then(text_key), b.description.as_deref().and_then(text_key), asc),
                2 => by(a.provider.as_deref().and_then(text_key), b.provider.as_deref().and_then(text_key), asc),
                3 => by(a.version.as_deref().and_then(version_key), b.version.as_deref().and_then(version_key), asc),
                4 => by(signed_key(a), signed_key(b), asc),
                _ => by(path_key(a), path_key(b), asc),
            }
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let checked = list.iter().filter(|d| sig(d).is_some()).count();
        let unsigned = list.iter().filter(|d| sig(d) == Some(Some(false))).count();
        let status = if checked < list.iter().filter(|d| d.path.is_some()).count() {
            format!("{} loaded, checking signatures ({checked} done)", list.len())
        } else {
            format!("{} loaded, {unsigned} unsigned", list.len())
        };
        text::hint(ui, status, p);
        ui.add_space(4.0);
        self.table(ui, &rows, &sig, sort, p);
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        rows: &[&Driver],
        sig: &dyn Fn(&Driver) -> Option<Option<bool>>,
        sort: crate::widgets::columns::SortState,
        p: Palette,
    ) {
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        let cols = [
            columns::Col::text("Name", Column::initial(170.0).at_least(100.0).clip(true)),
            columns::Col::text("Description", Column::remainder().at_least(120.0).clip(true)),
            columns::Col::text("Provider", Column::initial(190.0).at_least(100.0).clip(true)),
            columns::Col::text("Version", Column::initial(150.0).at_least(80.0).clip(true)),
            columns::Col::text("Signed", Column::initial(80.0).at_least(64.0)),
            columns::Col::text("File", Column::initial(320.0).at_least(140.0).clip(true)),
        ];
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let d = rows[r];
            let (t, color) = match c {
                0 => (d.name.clone(), p.text),
                1 => (d.description.clone().unwrap_or_default(), p.muted),
                2 => (d.provider.clone().unwrap_or_default(), p.muted),
                3 => (d.version.clone().unwrap_or_default(), p.muted),
                4 => {
                    let (t, color) = match sig(d) {
                        Some(Some(true)) => ("Yes", p.muted),
                        Some(Some(false)) => ("No", p.text),
                        Some(None) => ("Unknown", p.muted),
                        None if d.path.is_none() => ("Unknown", p.muted),
                        None => ("…", p.muted),
                    };
                    (t.to_string(), color)
                }
                _ => {
                    let path = d.path.as_ref().map(|x| x.display().to_string()).unwrap_or_default();
                    ui.label(RichText::new(path).color(p.muted));
                    return;
                }
            };
            columns::text(ui, RichText::new(t).color(color));
        };
        let id = |r: usize| egui::Id::unique(&rows[r].name);
        let on_row = |r: usize, resp: egui::Response| {
            let d = rows[r];
            let targets = columns::targets(&resp.ctx, "drivers", r, rows.len(), &id);
            crate::widgets::keys::row_menu(&resp, |ui| {
                if targets.len() > 1 {
                    ui.label(RichText::new(format!("{} drivers selected", targets.len())).weak());
                    ui.separator();
                    let col =
                        |f: &dyn Fn(usize) -> String| targets.iter().map(|&i| f(i)).collect::<Vec<_>>().join("\n");
                    crate::widgets::menu::copy_menu(
                        ui,
                        &[
                            ("Names", col(&|i| rows[i].name.clone())),
                            (
                                "Paths",
                                col(&|i| rows[i].path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()),
                            ),
                        ],
                    );
                    return;
                }
                let control = procwatch_platform::process_control();
                if let Some(path) = &d.path {
                    if crate::widgets::access::button(ui, "Open file location").clicked() {
                        let _ = control.reveal(path);
                    }
                    if control.capabilities().properties && crate::widgets::access::button(ui, "Properties").clicked() {
                        let _ = control.properties(path);
                    }
                }
                if crate::widgets::access::button(ui, "Search online").clicked() {
                    let _ = control
                        .open_url(&format!("https://www.bing.com/search?q={}", crate::actions_ui::url_encode(&d.name)));
                }
                crate::widgets::menu::copy_menu(ui, &[("Name", d.name.clone())]);
            });
        };
        columns::Table::new("drivers", &cols).keyboard(&id).show(ui, sort, p, rows.len(), cell, on_row);
    }
}
