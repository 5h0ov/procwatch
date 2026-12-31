//! Recorder: record what procwatch sees to a file, then open it to see what happened, when, and
//! which apps did it. Recording runs on the collector thread (see `app::Books`), so it carries on
//! while the window is in the tray.
use crate::app::Books;
use crate::format;
use crate::theme::Palette;
use crate::widgets::text;
use egui::{RichText, Sense, Ui, Vec2};
use procwatch_core::recorder::{self, AppSummary, Recorder, Recording};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DURATIONS: [(Option<u64>, &str); 4] =
    [(None, "Until I stop it"), (Some(10), "10 minutes"), (Some(60), "1 hour"), (Some(8 * 60), "8 hours")];

/// A recording being read on a background thread; filled in when it's done.
type Pending = Arc<Mutex<Option<std::io::Result<Recording>>>>;

pub struct RecorderPage {
    dir: PathBuf,
    minutes: Option<u64>,
    list: Option<Vec<(PathBuf, u64)>>,
    /// A recording being read on a background thread (large ones take a moment).
    loading: Option<(PathBuf, Pending)>,
    open: Option<Opened>,
    message: Option<String>,
}

struct Opened {
    path: PathBuf,
    rec: Recording,
    summary: Vec<AppSummary>,
    /// Frame shown in "At this moment".
    cursor: usize,
}

impl RecorderPage {
    pub fn new(data_dir: &Path) -> Self {
        Self { dir: data_dir.join("recordings"), minutes: None, list: None, loading: None, open: None, message: None }
    }

    pub fn ui(&mut self, ui: &mut Ui, books: &Arc<Mutex<Books>>, interval_ms: u64, p: Palette) {
        // A recording that ended by itself (time limit) or failed.
        if let Some(r) = books.lock().unwrap().recorder_ended.take() {
            self.list = None;
            self.message = Some(match r {
                Ok(path) => format!("Recording finished: {}", stem(&path)),
                Err(e) => e,
            });
        }
        self.poll_loading();

        text::page_header(
            ui,
            "Recorder",
            "Saves each app's CPU, memory, power and disk use every refresh, also from the tray. About 5 MB an hour.",
            p,
        );
        ui.add_space(12.0);
        self.controls(ui, books, interval_ms, p);
        if let Some(m) = &self.message {
            ui.add_space(6.0);
            text::hint(ui, m.as_str(), p);
        }
        ui.add_space(14.0);

        if self.open.is_some() {
            self.opened(ui, p);
        } else {
            self.recordings(ui, books, p);
        }
    }

    fn controls(&mut self, ui: &mut Ui, books: &Arc<Mutex<Books>>, interval_ms: u64, p: Palette) {
        let mut b = books.lock().unwrap();
        if let Some(r) = &b.recorder {
            let (elapsed, limit, bytes, name) = (r.elapsed(), r.limit(), r.bytes(), stem(r.path()));
            ui.horizontal(|ui| {
                let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 4.5, egui::Color32::from_rgb(0xE5, 0x48, 0x4D));
                let of = limit.map(|l| format!(" of {}", clock(l.as_secs_f32()))).unwrap_or_default();
                ui.label(
                    RichText::new(format!(
                        "Recording · {}{of} · {}",
                        clock(elapsed.as_secs_f32()),
                        format::amount(bytes)
                    ))
                    .color(p.text),
                );
                ui.add_space(12.0);
                if crate::widgets::access::button(ui, "Stop").clicked() {
                    let r = b.recorder.take().expect("checked above");
                    self.message = Some(match r.finish() {
                        Ok(_) => format!("Saved {name}."),
                        Err(e) => format!("Couldn't finish the recording: {e}"),
                    });
                    self.list = None;
                }
            });
            // The clock above ticks with each update; nothing else needs a faster refresh.
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Record for").color(p.muted));
            ui.add_space(6.0);
            crate::widgets::controls::segmented(ui, &mut self.minutes, DURATIONS);
            ui.add_space(12.0);
            if crate::widgets::access::button(ui, "Start recording").clicked() {
                let stamp = format!(
                    "{}-{:02}",
                    procwatch_platform::local_datetime().replace(':', "-"),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() % 60)
                );
                match Recorder::start(&self.dir, &stamp, interval_ms, self.minutes.map(|m| Duration::from_secs(m * 60)))
                {
                    Ok(r) => {
                        b.recorder = Some(r);
                        self.message = None;
                        self.list = None;
                    }
                    Err(e) => self.message = Some(format!("Couldn't start recording: {e}")),
                }
            }
        });
    }

    fn recordings(&mut self, ui: &mut Ui, books: &Arc<Mutex<Books>>, p: Palette) {
        let list = self.list.get_or_insert_with(|| recorder::list(&self.dir)).clone();
        let active = books.lock().unwrap().recorder.as_ref().map(|r| r.path().to_path_buf());
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recordings").size(15.0).color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.dir.exists() && crate::widgets::access::button(ui, "Open folder").clicked() {
                    let _ = procwatch_platform::process_control().reveal(&self.dir);
                }
            });
        });
        ui.add_space(6.0);
        if list.is_empty() {
            text::empty(ui, "No recordings yet.", p);
            return;
        }
        if let Some((path, _)) = &self.loading {
            text::busy(ui, &format!("Opening {}…", stem(path)), p);
        }
        let mut open = None;
        let mut delete = None;
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        const KEY: &str = "recorder:recordings";
        // Names are start times, so newest first.
        let sort = columns::sort(KEY, columns::SortState { col: 0, asc: false });
        let mut list = list;
        list.sort_by(|a, b| match sort.col {
            0 => columns::by(columns::text_key(&stem(&a.0)), columns::text_key(&stem(&b.0)), sort.asc),
            _ => columns::by(Some(a.1), Some(b.1), sort.asc),
        });
        // The Open / Delete buttons stay last, unnamed.
        let cols = [
            columns::Col::text("Recording", Column::initial(220.0).at_least(140.0).clip(true)),
            columns::Col::num("Size", Column::initial(90.0).at_least(70.0)),
            columns::Col::pinned(Column::remainder().at_least(130.0)),
        ];
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let (path, size) = &list[r];
            let recording_now = active.as_ref() == Some(path);
            match c {
                0 => {
                    columns::text(ui, RichText::new(stem(path)).color(p.text));
                }
                1 => {
                    let v = if recording_now { "recording…".to_string() } else { format::amount(*size) };
                    columns::text(ui, RichText::new(v).color(p.muted));
                }
                _ => {
                    columns::cell_gap(ui);
                    if ui.add_enabled(!recording_now, egui::Button::new("Open")).clicked() {
                        open = Some(path.clone());
                    }
                    if ui.add_enabled(!recording_now, egui::Button::new("Delete")).clicked() {
                        delete = Some(path.clone());
                    }
                }
            }
        };
        let id = |r: usize| egui::Id::unique(&list[r].0);
        let entered = std::cell::Cell::new(None);
        let on_enter = |r: usize| entered.set(Some(r));
        columns::Table::new(KEY, &cols).row_height(34.0).selectable(&id).on_enter(&on_enter).show(
            ui,
            sort,
            p,
            list.len(),
            cell,
            |_, _| {},
        );
        // Enter does what the Open button does, which is off for the one being recorded.
        let entered = entered.get().map(|r| list[r].0.clone()).filter(|path| active.as_ref() != Some(path));
        let open = open.or(entered);
        if let Some(path) = open {
            self.load(ui.ctx(), path);
        }
        if let Some(path) = delete {
            // To the Recycle Bin, so a slip can be undone.
            self.message = Some(match procwatch_platform::recycle(&path) {
                Ok(()) => format!("Moved {} to the Recycle Bin.", stem(&path)),
                Err(e) => format!("Couldn't delete it. {e}"),
            });
            self.list = None;
        }
    }

    fn load(&mut self, ctx: &egui::Context, path: PathBuf) {
        let slot = Arc::new(Mutex::new(None));
        let (out, p, ctx) = (slot.clone(), path.clone(), ctx.clone());
        std::thread::spawn(move || {
            *out.lock().unwrap() = Some(recorder::load(&p));
            ctx.request_repaint();
        });
        self.loading = Some((path, slot));
    }

    fn poll_loading(&mut self) {
        let Some((path, slot)) = &self.loading else { return };
        let Some(result) = slot.lock().unwrap().take() else { return };
        let path = path.clone();
        self.loading = None;
        match result {
            Ok(rec) if rec.frames.is_empty() => self.message = Some(format!("{} has no data yet.", stem(&path))),
            Ok(rec) => {
                let summary = recorder::summarise(&rec.frames);
                let cursor = busiest_frame(&rec);
                self.open = Some(Opened { path, rec, summary, cursor });
            }
            Err(e) => self.message = Some(format!("Couldn't open {}. {e}", stem(&path))),
        }
    }

    fn opened(&mut self, ui: &mut Ui, p: Palette) {
        let mut close = false;
        let mut export = false;
        let o = self.open.as_mut().expect("checked by caller");
        let frames = &o.rec.frames;
        let span = frames.last().map_or(0.0, |f| f.t);
        ui.horizontal(|ui| {
            if crate::widgets::access::button(ui, "← All recordings").clicked() {
                close = true;
            }
            ui.add_space(10.0);
            ui.label(RichText::new(stem(&o.path)).size(15.0).color(p.text));
            ui.label(RichText::new(format!("· {} · {} samples", clock(span), frames.len())).color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                export = crate::widgets::access::button(ui, "Export CSV").clicked();
            });
        });
        ui.add_space(10.0);

        // Three strips over the whole recording, with the "At this moment" cursor across them.
        let mem: Vec<Option<f32>> = frames
            .iter()
            .map(|f| (f.mem_total > 0).then_some(f.mem_used as f32 * 100.0 / f.mem_total as f32))
            .collect();
        let cpu: Vec<Option<f32>> = frames.iter().map(|f| Some(f.cpu_percent)).collect();
        let pw: Vec<Option<f32>> = frames.iter().map(|f| f.power_w).collect();
        let has_power = pw.iter().any(Option::is_some);
        let pw_max = crate::widgets::chart::auto_max(pw.iter().copied(), 5.0);
        use crate::widgets::chart::{self, fmt};
        type Strip<'a> = (&'a str, Vec<Option<f32>>, f32, String, fn(f32) -> String);
        let mut strips: Vec<Strip> =
            vec![("CPU", cpu, 100.0, format!("{:.0}%", frames[o.cursor].cpu_percent), fmt::percent)];
        if has_power {
            strips.push(("CPU power", pw, pw_max, format::watts(frames[o.cursor].power_w), fmt::watts));
        }
        strips.push(("Memory", mem.clone(), 100.0, format!("{:.0}%", mem[o.cursor].unwrap_or(0.0)), fmt::percent));
        for (name, values, max, now, unit) in strips {
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(12.0).color(p.muted));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(now).size(12.0).color(p.text));
                });
            });
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::click_and_drag());
            let slots = (rect.width() as usize).max(2);
            let shown = bucket(&values, slots);
            // The recording's own cursor (below) does what the hover readout would; the x axis is the
            // recording's timeline, not "seconds ago".
            let o_chart = chart::Opts { ago: false, hover: false, ..chart::Opts::new(unit) };
            chart::line(ui, rect, shown.iter().copied(), max, p.accent, p, shown.len(), o_chart);
            // Click or drag on any strip to move the cursor.
            if let Some(pos) = resp.interact_pointer_pos() {
                let f = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
                o.cursor = ((f * (frames.len() - 1) as f32).round() as usize).min(frames.len() - 1);
            }
            let x = rect.left() + rect.width() * o.cursor as f32 / (frames.len().max(2) - 1) as f32;
            ui.painter().vline(x, rect.y_range(), egui::Stroke::new(1.0, p.text.gamma_multiply(0.6)));
            ui.add_space(6.0);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("At {}", clock(frames[o.cursor].t))).color(p.text));
            text::hint(ui, "· click or drag on a chart to move; ← → step", p);
        });
        // Arrow keys step through the recording.
        let (left, right) = ui.input(|i| (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight)));
        if left {
            o.cursor = o.cursor.saturating_sub(1);
        }
        if right {
            o.cursor = (o.cursor + 1).min(frames.len() - 1);
        }
        ui.add_space(10.0);

        let now = frames[o.cursor].clone();
        ui.columns(2, |cols| {
            moment(&mut cols[0], &now, p);
            whole(&mut cols[1], o, p);
        });

        if export {
            let out = o.path.with_extension("csv");
            self.message = Some(match recorder::export_csv(&o.rec, &out) {
                Ok(()) => {
                    let _ = procwatch_platform::process_control().reveal(&out);
                    format!(
                        "Exported {}.",
                        out.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    )
                }
                Err(e) => format!("Couldn't export. {e}"),
            });
        }
        if close {
            self.open = None;
        }
    }
}

/// The busiest processes at the cursor.
fn moment(ui: &mut Ui, f: &recorder::Frame, p: Palette) {
    ui.label(RichText::new("At this moment").size(14.0).color(p.text));
    ui.add_space(4.0);
    // Processes of the same app added together, like the whole-recording table.
    let mut procs: Vec<recorder::ProcSample> = Vec::new();
    for s in &f.procs {
        match procs.iter_mut().find(|a| a.name == s.name) {
            Some(a) => {
                a.cpu_percent += s.cpu_percent;
                a.power_w += s.power_w;
                a.private_mb += s.private_mb;
            }
            None => procs.push(s.clone()),
        }
    }
    use crate::widgets::columns;
    use crate::widgets::columns::Column;
    const KEY: &str = "recorder:moment";
    // Busiest first: most CPU, then most power.
    let sort = columns::sort(KEY, columns::SortState { col: 1, asc: false });
    let busiest = |a: &recorder::ProcSample, b: &recorder::ProcSample| {
        b.cpu_percent.total_cmp(&a.cpu_percent).then(b.power_w.total_cmp(&a.power_w))
    };
    let by_col = |a: &recorder::ProcSample, b: &recorder::ProcSample| match sort.col {
        0 => columns::by(columns::text_key(&a.name), columns::text_key(&b.name), sort.asc),
        1 => columns::by(Some(a.cpu_percent), Some(b.cpu_percent), sort.asc),
        2 => columns::by(Some(a.power_w), Some(b.power_w), sort.asc),
        _ => columns::by(Some(a.private_mb), Some(b.private_mb), sort.asc),
    };
    // Only the top 40 are listed: the top by the sorted number, or (sorted by name) the busiest 40
    // in name order, so a name sort doesn't swap busy apps for ones that start with "A".
    procs.sort_by(busiest);
    if sort.col != 0 {
        procs.sort_by(|a, b| by_col(a, b).then_with(|| busiest(a, b)));
    }
    procs.truncate(40);
    if sort.col == 0 {
        procs.sort_by(by_col);
    }
    let cols = [
        columns::Col::text("App", Column::remainder().at_least(100.0).clip(true)),
        columns::Col::num("CPU", Column::initial(64.0).at_least(52.0)),
        columns::Col::num("Power", Column::initial(64.0).at_least(52.0)),
        columns::Col::num("Memory", Column::initial(80.0).at_least(60.0)),
    ];
    let cell = |ui: &mut Ui, r: usize, c: usize| {
        let s = &procs[r];
        let v = match c {
            0 => return crate::widgets::icons::named_cell(ui, &s.name, p.text),
            1 => format!("{:.1}%", s.cpu_percent),
            2 => format!("{:.1} W", s.power_w),
            _ => format::amount(s.private_mb as u64 * 1024 * 1024),
        };
        columns::text(ui, v);
    };
    let id = |r: usize| egui::Id::unique(&procs[r].name);
    columns::Table::new(KEY, &cols).selectable(&id).show(ui, sort, p, procs.len(), cell, |_, _| {});
}

/// Per-app totals over the whole recording.
fn whole(ui: &mut Ui, o: &mut Opened, p: Palette) {
    ui.label(RichText::new("Whole recording").size(14.0).color(p.text));
    ui.add_space(4.0);
    use crate::widgets::columns;
    use crate::widgets::columns::Column;
    // The same table as everywhere else: click to sort (again to reverse), drag to reorder.
    let sort = columns::sort("recorder", columns::SortState { col: 1, asc: false });
    o.summary.sort_by(|a, b| {
        let num = |x: &AppSummary| -> f64 {
            match sort.col {
                1 => x.avg_cpu as f64,
                2 => x.peak_cpu as f64,
                3 => x.energy_wh,
                4 => x.peak_mb as f64,
                5 => x.read_bytes,
                _ => x.written_bytes,
            }
        };
        match sort.col {
            0 => columns::by(columns::text_key(&a.name), columns::text_key(&b.name), sort.asc),
            _ => columns::by(Some(num(a)), Some(num(b)), sort.asc),
        }
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let cols = [
        columns::Col::text("App", Column::remainder().at_least(120.0).clip(true)),
        columns::Col::num("Avg CPU", Column::initial(76.0).at_least(60.0)),
        columns::Col::num("Peak CPU", Column::initial(76.0).at_least(60.0)),
        columns::Col::num("Energy", Column::initial(84.0).at_least(64.0)),
        columns::Col::num("Peak memory", Column::initial(96.0).at_least(70.0)),
        columns::Col::num("Read", Column::initial(76.0).at_least(60.0)),
        columns::Col::num("Written", Column::initial(76.0).at_least(60.0)),
    ];
    let rows = &o.summary;
    let cell = |ui: &mut Ui, r: usize, c: usize| {
        let a = &rows[r];
        let (v, color) = match c {
            0 => return crate::widgets::icons::named_cell(ui, &a.name, p.text),
            1 => (format!("{:.1}%", a.avg_cpu), p.muted),
            2 => (format!("{:.1}%", a.peak_cpu), p.muted),
            3 => (energy(a.energy_wh), p.muted),
            4 => (format::amount(a.peak_mb as u64 * 1024 * 1024), p.muted),
            5 => (format::amount(a.read_bytes as u64), p.muted),
            _ => (format::amount(a.written_bytes as u64), p.muted),
        };
        columns::text(ui, RichText::new(v).color(color));
    };
    let id = |r: usize| egui::Id::unique(&rows[r].name);
    columns::Table::new("recorder", &cols).selectable(&id).show(ui, sort, p, rows.len(), cell, |_, _| {});
}

/// Where the cursor starts: the busiest moment, which is usually what you came to see.
fn busiest_frame(rec: &Recording) -> usize {
    rec.frames.iter().enumerate().max_by(|a, b| a.1.cpu_percent.total_cmp(&b.1.cpu_percent)).map_or(0, |(i, _)| i)
}

/// Fits a long series into `n` points, keeping each bucket's highest value so short spikes
/// still show (an average would flatten them).
fn bucket(values: &[Option<f32>], n: usize) -> Vec<Option<f32>> {
    if values.len() <= n {
        return values.to_vec();
    }
    (0..n)
        .map(|i| {
            let (a, b) = (i * values.len() / n, ((i + 1) * values.len() / n).max(i * values.len() / n + 1));
            values[a..b].iter().flatten().copied().reduce(f32::max)
        })
        .collect()
}

fn stem(p: &Path) -> String {
    p.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// "1:02:03" or "2:03".
fn clock(secs: f32) -> String {
    let s = secs.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn energy(wh: f64) -> String {
    if wh >= 1.0 {
        format!("{wh:.2} Wh")
    } else {
        format!("{:.0} mWh", wh * 1000.0)
    }
}
