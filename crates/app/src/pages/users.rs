//! Users: everyone signed in, with the CPU, memory, power and disk their processes use, and those
//! processes. Like Task Manager's Users tab. Processes are matched to users by session.
use crate::format;
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::model::{ProcessRow, Snapshot};
use procwatch_core::users::UserSession;
use std::time::Duration;

/// Sign-ins change rarely; re-read the session list this often.
const SESSIONS_EVERY: Duration = Duration::from_secs(5);
/// Processes listed per user before "and N more".
const SHOWN: usize = 12;

#[derive(Default)]
pub struct UsersPage {
    sessions: Loader<Vec<UserSession>>,
}

struct Totals {
    cpu: f32,
    memory: u64,
    power: Option<f32>,
    disk: f64,
    count: usize,
}

fn totals(rows: &[&ProcessRow]) -> Totals {
    let power: Vec<f32> = rows.iter().filter_map(|r| r.power_watts).collect();
    Totals {
        cpu: rows.iter().filter_map(|r| r.cpu_percent).sum(),
        memory: rows.iter().filter_map(|r| r.private_bytes).sum(),
        power: (!power.is_empty()).then(|| power.iter().sum()),
        disk: rows.iter().map(|r| r.disk_read_bps.unwrap_or(0.0) + r.disk_write_bps.unwrap_or(0.0)).sum(),
        count: rows.len(),
    }
}

impl UsersPage {
    pub fn leave(&mut self) {
        self.sessions.leave();
    }

    pub fn ui(&mut self, ui: &mut Ui, snap: &Snapshot, p: Palette) {
        self.sessions.ensure(ui.ctx(), "procwatch-users", SESSIONS_EVERY, || procwatch_platform::user_sessions);
        ui.label(RichText::new("Users").size(20.0).color(p.text));
        ui.add_space(10.0);
        let Some(sessions) = self.sessions.get() else {
            text::busy(ui, "Reading users…", p);
            return;
        };
        if sessions.is_empty() {
            ui.label(RichText::new("No signed-in users could be read on this system.").color(p.muted));
            return;
        }
        crate::widgets::scroll::fill(ui, "users", |ui| {
            let single = sessions.len() == 1;
            for s in &sessions {
                let rows: Vec<&ProcessRow> =
                    snap.processes.iter().filter(|r| r.session_id == Some(s.session_id)).collect();
                let t = totals(&rows);
                user(ui, s, &rows, &t, single, p);
                ui.add_space(12.0);
            }
        });
    }
}

fn user(ui: &mut Ui, s: &UserSession, rows: &[&ProcessRow], t: &Totals, single: bool, p: Palette) {
    crate::theme::panel_around(ui, 12.0, p, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(RichText::new(&s.user).size(16.0).color(p.text));
            let state = if s.active { "signed in, active" } else { "signed in, switched away" };
            ui.label(RichText::new(state).size(12.0).color(p.muted));
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let stat = |ui: &mut Ui, k: &str, v: String| {
                ui.label(RichText::new(k).size(12.0).color(p.muted));
                ui.label(RichText::new(v).color(p.text));
                ui.add_space(14.0);
            };
            stat(ui, "Processes", t.count.to_string());
            stat(ui, "CPU", format::percent(Some(t.cpu)));
            stat(ui, "Memory", format::gigabytes(t.memory));
            stat(ui, "Power", format::watts(t.power));
            stat(ui, "Disk", format::rate(Some(t.disk)));
        });
        ui.add_space(6.0);
        // With one user, the list fills the page; with several, each shows its busiest few.
        let shown = if single { ((ui.available_height() - 40.0) / 22.0).max(SHOWN as f32) as usize } else { SHOWN };
        egui::CollapsingHeader::new(RichText::new("Processes").color(p.muted))
            .id_salt(("user-procs", s.session_id))
            .default_open(single)
            .show(ui, |ui| {
                procs(ui, s, rows, shown, p);
                if rows.len() > shown {
                    ui.label(
                        RichText::new(format!("and {} more, all in Overview's process list", rows.len() - shown))
                            .size(12.0)
                            .color(p.muted),
                    );
                }
            });
    });
}

/// One user's processes: the first `shown` of them in the table's sort (busiest CPU first until a
/// header is clicked).
fn procs(ui: &mut Ui, s: &UserSession, rows: &[&ProcessRow], shown: usize, p: Palette) {
    use crate::widgets::columns;
    use crate::widgets::columns::Column;
    let key = format!("users:{}", s.user);
    let sort = columns::sort(&key, columns::SortState { col: 2, asc: false });
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| match sort.col {
        0 => columns::by(columns::text_key(&a.name), columns::text_key(&b.name), sort.asc),
        1 => columns::by(Some(a.pid), Some(b.pid), sort.asc),
        2 => columns::by(a.cpu_percent, b.cpu_percent, sort.asc),
        3 => columns::by(a.private_bytes, b.private_bytes, sort.asc),
        _ => columns::by(a.power_watts, b.power_watts, sort.asc),
    });
    rows.truncate(shown);
    let cols = [
        columns::Col::text("Name", Column::remainder().at_least(120.0).clip(true)),
        columns::Col::num("PID", Column::initial(64.0).at_least(50.0)).asc_first(true),
        columns::Col::num("CPU", Column::initial(64.0).at_least(52.0)),
        columns::Col::num("Memory", Column::initial(84.0).at_least(64.0)),
        columns::Col::num("Power", Column::initial(72.0).at_least(56.0)),
    ];
    let cell = |ui: &mut Ui, i: usize, c: usize| {
        let r = rows[i];
        let (v, color) = match c {
            0 => return crate::widgets::icons::cell(ui, r.exe_path.as_deref(), RichText::new(&r.name).color(p.text)),
            1 => (r.pid.to_string(), p.muted),
            2 => (format::percent(r.cpu_percent), p.text),
            3 => (format::bytes(r.private_bytes, false), p.text),
            _ => (format::watts(r.power_watts), p.text),
        };
        columns::text(ui, RichText::new(v).color(color));
    };
    let id = |i: usize| egui::Id::unique((rows[i].pid, rows[i].start_time));
    columns::Table::new(&key, &cols).no_vscroll().row_height(22.0).selectable(&id).show(
        ui,
        sort,
        p,
        rows.len(),
        cell,
        |_, _| {},
    );
}
