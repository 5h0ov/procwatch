//! Benchmark: CPU, disk and internet tests and an overall score, each with its history (date,
//! result, a note) and Clear history. Tests run on a background thread and can be cancelled.
use crate::format;
use crate::theme::Palette;
use crate::widgets::text;
use egui::{RichText, Ui};
use procwatch_core::bench::{self, DiskResult, Entry, History, Kind, SCORE_VERSION};
use procwatch_core::model::Snapshot;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Disk test size: big enough to get past drive caches, small enough for a nearly full disk.
const DISK_BYTES: u64 = 1 << 30;
/// The most the internet test moves. It stops after 5 seconds, so only a fast line gets this far.
const DOWN_BYTES: u64 = 250_000_000;
const UP_BYTES: u64 = 100_000_000;
/// Above this CPU use before a run, results will be low and noisy: say so.
const BUSY_PERCENT: f32 = 20.0;

#[derive(Default)]
struct Run {
    kind: Option<Kind>,
    stage: String,
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU64>,
    /// Bytes or work units the current stage expects (0 = unknown).
    expected: u64,
    result: Option<Result<Entry, String>>,
}

pub struct BenchmarkPage {
    tab: Kind,
    run: Arc<Mutex<Run>>,
    history: History,
    path: PathBuf,
    disk_dir: PathBuf,
    picked: Arc<Mutex<Option<PathBuf>>>,
    confirm_clear: bool,
    auto_ran: bool,
}

impl BenchmarkPage {
    pub fn new(data_dir: &std::path::Path) -> Self {
        let path = data_dir.join("benchmarks.json");
        Self {
            tab: Kind::Cpu,
            run: Default::default(),
            history: History::load(&path),
            path,
            disk_dir: std::env::temp_dir(),
            picked: Default::default(),
            confirm_clear: false,
            auto_ran: false,
        }
    }

    fn running(&self) -> bool {
        self.run.lock().unwrap().kind.is_some()
    }

    fn start(&self, kind: Kind, ctx: &egui::Context) {
        let run = self.run.clone();
        let dir = self.disk_dir.clone();
        let ctx = ctx.clone();
        let (cancel, progress) = {
            let mut r = run.lock().unwrap();
            *r = Run { kind: Some(kind), ..Default::default() };
            (r.cancel.clone(), r.progress.clone())
        };
        std::thread::spawn(move || {
            let stage = |s: &str, expected: u64| {
                let mut r = run.lock().unwrap();
                r.stage = s.into();
                r.expected = expected;
                r.progress.store(0, Ordering::Relaxed);
                ctx.request_repaint();
            };
            let cancelled = || cancel.load(Ordering::Relaxed);
            let result: Result<Option<String>, String> = (|| {
                let cpu = |stage: &dyn Fn(&str, u64)| -> Option<(f64, f64)> {
                    stage("CPU, one core", 0);
                    let s = bench::cpu_single(&cancel, &progress)?;
                    stage("CPU, all cores", 0);
                    let m = bench::cpu_multi(&cancel, &progress)?;
                    Some((s, m))
                };
                let disk = |stage: &dyn Fn(&str, u64)| -> Result<Option<DiskResult>, String> {
                    // Never fill a nearly full drive: keep at least 2 GB free after the test file.
                    let dir_s = dir.to_string_lossy().to_lowercase();
                    let vol = procwatch_platform::volumes()
                        .into_iter()
                        .filter(|v| dir_s.starts_with(&v.root.to_string_lossy().to_lowercase()))
                        .max_by_key(|v| v.root.as_os_str().len());
                    if let Some(v) = vol {
                        if v.free < DISK_BYTES + (2 << 30) {
                            return Err(format!(
                                "{} has only {} free; the test needs 3 GB. Choose a folder on another drive.",
                                v.root.display(),
                                format::gigabytes(v.free)
                            ));
                        }
                    }
                    stage("Disk, writing then reading 1 GB", 2 * DISK_BYTES);
                    bench::disk(&dir, DISK_BYTES, &cancel, &progress, procwatch_platform::uncached_io)
                        .map_err(|e| format!("The disk test failed: {e}"))
                };
                Ok(match kind {
                    Kind::Cpu => cpu(&stage).map(|(s, m)| format!("Single {s:.0} · Multi {m:.0}")),
                    Kind::Disk => {
                        disk(&stage)?.map(|d| format!("Write {} · Read {}", speed(d.write_bps), speed(d.read_bps)))
                    }
                    Kind::Internet => {
                        stage("Downloading", procwatch_platform::speedtest::PROGRESS_FULL);
                        let d = procwatch_platform::speedtest::download(DOWN_BYTES, &cancel, &progress)
                            .map_err(|e| e.to_string())?;
                        let Some(d) = d else { return Ok(None) };
                        stage("Uploading", procwatch_platform::speedtest::PROGRESS_FULL);
                        let u = procwatch_platform::speedtest::upload(UP_BYTES, &cancel, &progress)
                            .map_err(|e| e.to_string())?;
                        u.map(|u| {
                            format!("Download {} · Upload {}", format::bits(Some(d / 8.0)), format::bits(Some(u / 8.0)))
                        })
                    }
                    Kind::Overall => {
                        let Some((s, m)) = cpu(&stage) else { return Ok(None) };
                        let Some(d) = disk(&stage)? else { return Ok(None) };
                        Some(format!(
                            "Score {:.0} (single {s:.0}, multi {m:.0}, write {}, read {})",
                            bench::overall(s, m, d),
                            speed(d.write_bps),
                            speed(d.read_bps)
                        ))
                    }
                })
            })();
            let mut r = run.lock().unwrap();
            r.result = match result {
                Ok(Some(summary)) if !cancelled() => Some(Ok(Entry {
                    when: procwatch_platform::local_datetime(),
                    kind,
                    score_version: SCORE_VERSION,
                    summary,
                    note: String::new(),
                })),
                Ok(_) => None,
                Err(e) => Some(Err(e)),
            };
            r.kind = None;
            ctx.request_repaint();
        });
    }

    pub fn ui(&mut self, ui: &mut Ui, snap: &Snapshot, p: Palette) {
        // Testing: PROCWATCH_BENCH=cpu|disk|internet|overall runs that test once when the page opens.
        if !self.auto_ran {
            self.auto_ran = true;
            let kind = match std::env::var("PROCWATCH_BENCH").as_deref() {
                Ok("cpu") => Some(Kind::Cpu),
                Ok("disk") => Some(Kind::Disk),
                Ok("internet") => Some(Kind::Internet),
                Ok("overall") => Some(Kind::Overall),
                _ => None,
            };
            if let Some(k) = kind {
                self.tab = k;
                self.start(k, ui.ctx());
            }
        }
        // A finished run goes into the history.
        let finished = self.run.lock().unwrap().result.take();
        let mut error = None;
        match finished {
            Some(Ok(e)) => {
                self.history.entries.insert(0, e);
                self.history.save(&self.path);
            }
            Some(Err(e)) => error = Some(e),
            None => {}
        }
        if let Some(d) = self.picked.lock().unwrap().take() {
            self.disk_dir = d;
        }

        ui.horizontal(|ui| {
            text::title(ui, "Benchmark", p);
            ui.add_space(16.0);
            let mut tabs = vec![(Kind::Cpu, "CPU"), (Kind::Disk, "Disk")];
            if procwatch_platform::speedtest::host().is_some() {
                tabs.push((Kind::Internet, "Internet"));
            }
            tabs.push((Kind::Overall, "Overall"));
            crate::widgets::controls::segmented(ui, &mut self.tab, tabs);
        });
        ui.add_space(8.0);
        ui.label(RichText::new(describe(self.tab)).color(p.muted));
        ui.add_space(8.0);

        let busy = snap.system.cpu_busy_percent;
        ui.horizontal(|ui| {
            if self.running() {
                let r = self.run.lock().unwrap();
                crate::widgets::text::spinner(ui, p);
                let done = r.progress.load(Ordering::Relaxed);
                let pct = if r.expected > 0 {
                    format!(" {:.0}%", done as f64 / r.expected as f64 * 100.0)
                } else {
                    String::new()
                };
                ui.label(RichText::new(format!("{}{pct}", r.stage)).color(p.text));
                if crate::widgets::access::button(ui, "Cancel").clicked() {
                    r.cancel.store(true, Ordering::Relaxed);
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            } else if crate::widgets::access::button(ui, "Run").clicked() {
                self.start(self.tab, ui.ctx());
            }
            if matches!(self.tab, Kind::Disk | Kind::Overall) && !self.running() {
                ui.add_space(12.0);
                ui.label(RichText::new(format!("Test folder: {}", self.disk_dir.display())).color(p.muted));
                if crate::widgets::access::button(ui, "Change…").clicked() {
                    let (slot, ctx) = (self.picked.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        *slot.lock().unwrap() = procwatch_platform::pick_folder();
                        ctx.request_repaint();
                    });
                }
            }
        });
        if !self.running() && matches!(self.tab, Kind::Cpu | Kind::Overall) && busy > BUSY_PERCENT {
            text::hint(
                ui,
                format!("Your PC is busy ({busy:.0}% CPU). Scores will be lower and vary: close other apps first."),
                p,
            );
        }
        if let Some(e) = error {
            ui.label(RichText::new(e).color(p.text));
        }
        ui.add_space(12.0);
        self.history_table(ui, p);
    }

    fn history_table(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("History").size(15.0).color(p.text));
            let any = self.history.entries.iter().any(|e| e.kind == self.tab);
            if any && ui.small_button("Clear history").clicked() {
                self.confirm_clear = true;
            }
            if self.confirm_clear {
                ui.label(RichText::new("Delete all saved results here?").color(p.muted));
                if ui.small_button("Delete").clicked() {
                    let k = self.tab;
                    self.history.entries.retain(|e| e.kind != k);
                    self.history.save(&self.path);
                    self.confirm_clear = false;
                }
                if ui.small_button("Keep").clicked() {
                    self.confirm_clear = false;
                }
            }
        });
        ui.add_space(4.0);
        let tab = self.tab;
        let mut changed = false;
        let mut rows: Vec<usize> =
            (0..self.history.entries.len()).filter(|&i| self.history.entries[i].kind == tab).collect();
        if rows.is_empty() {
            text::empty(ui, "No results yet.", p);
            return;
        }
        use crate::widgets::columns;
        use crate::widgets::columns::Column;
        const KEY: &str = "benchmark:history";
        // Newest first ("YYYY-MM-DD HH:MM" sorts as text); runs in the same minute keep the
        // history's own order, which is newest first too.
        let sort = columns::sort(KEY, columns::SortState { col: 0, asc: false });
        let entries = &self.history.entries;
        rows.sort_by(|&a, &b| {
            let (x, y) = (&entries[a], &entries[b]);
            match sort.col {
                0 => columns::by(columns::text_key(&x.when), columns::text_key(&y.when), sort.asc),
                1 => columns::by(columns::text_key(&x.summary), columns::text_key(&y.summary), sort.asc),
                _ => columns::by(columns::text_key(&x.note), columns::text_key(&y.note), sort.asc),
            }
            .then(a.cmp(&b))
        });
        let cols = [
            columns::Col::text("When", Column::initial(150.0).at_least(120.0)).asc_first(false),
            columns::Col::text("Result", Column::initial(520.0).at_least(200.0).clip(true)),
            columns::Col::text("Note", Column::remainder().at_least(160.0)),
        ];
        let entries = &mut self.history.entries;
        let cell = |ui: &mut Ui, r: usize, c: usize| {
            let i = rows[r];
            let e = &mut entries[i];
            let old = e.score_version != SCORE_VERSION;
            match c {
                0 => {
                    columns::text(ui, RichText::new(&e.when).color(p.muted));
                }
                1 => {
                    let t =
                        if old { format!("{} (older scoring, not comparable)", e.summary) } else { e.summary.clone() };
                    columns::text(ui, RichText::new(t).color(if old { p.muted } else { p.text }));
                }
                _ => {
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut e.note)
                                // Keyed by entry, so focus stays put when sorting by Note moves
                                // the row being typed in.
                                .id_salt(("bench-note", i))
                                .hint_text("Add a note")
                                .desired_width(f32::INFINITY),
                        )
                        .lost_focus()
                    {
                        changed = true;
                    }
                }
            }
        };
        let id = |r: usize| egui::Id::unique(("bench", rows[r]));
        columns::Table::new(KEY, &cols).row_height(28.0).selectable(&id).show(ui, sort, p, rows.len(), cell, |_, _| {});
        if changed {
            self.history.save(&self.path);
        }
    }
}

fn speed(bps: f64) -> String {
    if bps >= 1e9 {
        format!("{:.2} GB/s", bps / 1e9)
    } else {
        format!("{:.0} MB/s", bps / 1e6)
    }
}

fn describe(k: Kind) -> String {
    match k {
        Kind::Cpu => "Single- and multi-core scores from a fixed 5-second mixed workload.".into(),
        Kind::Disk => "Writes, reads and deletes a 1 GB file in the chosen folder, past the system cache.".into(),
        Kind::Internet => format!(
            "Run downloads then uploads for 5 seconds each with {}'s public speed test, up to {} MB and {} MB. \
             Nothing else here uses the network.",
            procwatch_platform::speedtest::host().unwrap_or("a public"),
            DOWN_BYTES / 1_000_000,
            UP_BYTES / 1_000_000
        ),
        Kind::Overall => "CPU and disk combined. Comparable only within this version of procwatch.".into(),
    }
}
