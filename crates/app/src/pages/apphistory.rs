//! App history: which apps used the most CPU, energy and disk today, this week or this month.
//! Collected by procwatch itself while it runs.
use crate::format;
use crate::theme::Palette;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::apphistory::AppHistory;

/// Windows offered when there's more data than they cover; "All" covers the rest.
const RANGES: [(usize, &str); 4] = [(7, "7 days"), (30, "30 days"), (90, "90 days"), (365, "1 year")];

pub struct AppHistoryPage {
    /// Days shown, ending today; `0` is everything kept.
    range: usize,
    search: String,
}

impl Default for AppHistoryPage {
    fn default() -> Self {
        Self { range: 1, search: String::new() }
    }
}

/// CPU time the way Task Manager shows it: h:mm:ss.
fn cpu_time(s: f64) -> String {
    let s = s.round() as u64;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn wh(v: f64) -> String {
    if v < 1.0 {
        format!("{:.0} mWh", v * 1000.0)
    } else {
        format!("{v:.2} Wh")
    }
}

impl AppHistoryPage {
    pub fn ui(&mut self, ui: &mut Ui, history: &AppHistory, today: &str, p: Palette) {
        ui.horizontal(|ui| {
            text::title(ui, "App history", p);
            ui.add_space(16.0);
            // Only the windows the saved data can fill: with 12 days kept that's Today, 7 days, All.
            let span = history.days_kept(today);
            let mut ranges = vec![(1, "Today".to_string())];
            ranges.extend(RANGES.into_iter().filter(|&(d, _)| d < span).map(|(d, l)| (d, l.to_string())));
            if span > 1 {
                ranges.push((0, format!("All ({span} days)")));
            }
            crate::widgets::controls::segmented(ui, &mut self.range, ranges);
            if self.range >= span {
                self.range = if span > 1 { 0 } else { 1 };
            }
            ui.add_space(12.0);
            crate::widgets::search::search(ui, &mut self.search, "Search apps", 220.0, p);
        });
        ui.add_space(4.0);
        let since = history.first_day().map_or_else(|| "now".to_string(), str::to_string);
        text::hint(
            ui,
            format!(
                "Collected by procwatch while it runs (since {since}); time it wasn't running isn't counted. {}",
                match history.keep_days() {
                    0 => "Kept forever.".to_string(),
                    d => format!("Kept {d} days."),
                }
            ),
            p,
        );
        ui.add_space(6.0);
        let days = if self.range == 0 { history.days_kept(today) } else { self.range };
        let q = self.search.to_lowercase();
        let mut rows: Vec<_> = history
            .totals(today, days)
            .into_iter()
            .filter(|(n, _)| crate::app::debug::shown(n) && (q.is_empty() || n.to_lowercase().contains(&q)))
            .collect();
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        // Most energy first; ties by name.
        let sort = columns::sort("apphistory", columns::SortState { col: 2, asc: false });
        rows.sort_by(|a, b| {
            let (x, y) = (&a.1, &b.1);
            match sort.col {
                0 => columns::by(columns::text_key(&a.0), columns::text_key(&b.0), sort.asc),
                1 => columns::by(Some(x.cpu_seconds), Some(y.cpu_seconds), sort.asc),
                2 => columns::by(Some(x.energy_wh), Some(y.energy_wh), sort.asc),
                3 => columns::by(Some(x.read_bytes), Some(y.read_bytes), sort.asc),
                _ => columns::by(Some(x.write_bytes), Some(y.write_bytes), sort.asc),
            }
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
        });
        if rows.is_empty() {
            text::empty(ui, "Nothing recorded for this period yet.", p);
            return;
        }
        let cols = [
            columns::Col::text("App", Column::remainder().at_least(140.0).clip(true)),
            columns::Col::num("CPU time", Column::initial(110.0).at_least(80.0)),
            columns::Col::num("Energy", Column::initial(110.0).at_least(80.0)),
            columns::Col::num("Disk read", Column::initial(110.0).at_least(80.0)),
            columns::Col::num("Disk written", Column::initial(110.0).at_least(80.0)),
        ];
        let cell = |ui: &mut Ui, i: usize, c: usize| {
            let (name, u) = &rows[i];
            let (t, color) = match c {
                0 => (name.clone(), p.text),
                1 => (cpu_time(u.cpu_seconds), p.muted),
                2 => (wh(u.energy_wh), p.muted),
                3 => (format::amount(u.read_bytes as u64), p.muted),
                _ => (format::amount(u.write_bytes as u64), p.muted),
            };
            columns::text(ui, RichText::new(t).color(color));
        };
        // Selectable with the keyboard so a long list can be walked through; there's no row menu.
        let id = |r: usize| egui::Id::unique(&rows[r].0);
        columns::Table::new("apphistory", &cols).keyboard(&id).show(ui, sort, p, rows.len(), cell, |_, _| {});
    }
}
