//! Disk space: pick a drive or folder, scan it, and see what takes the space as a list and a
//! treemap. Folders open on click; anything can go to the Recycle Bin (after asking).
use crate::format;
use crate::theme::Palette;
use crate::widgets::text;
use egui::{Color32, Pos2, Rect, RichText, Sense, Ui, Vec2};
use procwatch_core::diskscan::{files, scan, Folder, Progress};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// One thing in the current folder: a subfolder (opens on click) or a file.
#[derive(Clone)]
struct Item {
    name: String,
    bytes: u64,
    files: u64,
    folder: bool,
    /// The folded "N small folders" and "N other files" entries: shown, not openable or deletable.
    summary: bool,
}

/// Files in one folder: name and size in bytes.
type FileList = Vec<(String, u64)>;

#[derive(Default)]
pub struct DiskSpacePage {
    root: Option<PathBuf>,
    progress: Option<(Arc<Progress>, Instant)>,
    result: Arc<Mutex<Option<Folder>>>,
    /// Path from the scanned root to the folder being viewed.
    path: Vec<Box<str>>,
    /// Files of the folder being viewed (its path, then name and size), read when it's opened.
    files: Option<(Vec<Box<str>>, FileList)>,
    picked: Arc<Mutex<Option<PathBuf>>>,
    confirm: Option<Item>,
    message: Arc<Mutex<Option<String>>>,
    auto_scanned: bool,
}

impl DiskSpacePage {
    fn start(&mut self, root: PathBuf, ctx: &egui::Context) {
        if let Some((p, _)) = &self.progress {
            p.cancel.store(true, Ordering::Relaxed);
        }
        let progress = Arc::new(Progress::default());
        let (out, p, r, ctx) = (self.result.clone(), progress.clone(), root.clone(), ctx.clone());
        *self.result.lock().unwrap() = None;
        std::thread::spawn(move || {
            let f = scan(&r, &p);
            if !p.cancel.load(Ordering::Relaxed) {
                *out.lock().unwrap() = Some(f);
            }
            ctx.request_repaint();
        });
        self.root = Some(root);
        self.progress = Some((progress, Instant::now()));
        self.path.clear();
        self.files = None;
    }

    fn current_dir(&self) -> Option<PathBuf> {
        let mut p = self.root.clone()?;
        for n in &self.path {
            p.push(&**n);
        }
        Some(p)
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        // Testing: PROCWATCH_SCAN=<folder> starts a scan when the page first opens.
        if self.root.is_none() && self.progress.is_none() {
            if let Some(p) = std::env::var_os("PROCWATCH_SCAN").filter(|_| !self.auto_scanned) {
                self.auto_scanned = true;
                self.start(p.into(), ui.ctx());
            }
        }
        let picked = self.picked.lock().unwrap().take();
        if let Some(path) = picked {
            self.start(path, ui.ctx());
        }
        text::title(ui, "Disk space", p);
        ui.add_space(8.0);
        self.drives(ui, p);
        ui.add_space(10.0);

        let scanning = self.result.lock().unwrap().is_none() && self.progress.is_some();
        if scanning {
            if let Some((prog, started)) = self.progress.clone() {
                let mut cancel = false;
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        RichText::new(format!(
                            "Scanning {} — {} files, {} so far ({:.0} s)",
                            self.root.as_ref().map(|r| r.display().to_string()).unwrap_or_default(),
                            format::thousands(prog.files.load(Ordering::Relaxed)),
                            format::gigabytes(prog.bytes.load(Ordering::Relaxed)),
                            started.elapsed().as_secs_f64()
                        ))
                        .color(p.muted),
                    );
                    cancel = crate::widgets::access::button(ui, "Cancel").clicked();
                });
                if cancel {
                    prog.cancel.store(true, Ordering::Relaxed);
                    self.progress = None;
                    self.root = None;
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
            }
            return;
        }
        let has_result = self.result.lock().unwrap().is_some();
        if !has_result {
            ui.label(
                RichText::new("Pick a drive or folder to see what's taking space. Scanning changes nothing.")
                    .color(p.muted),
            );
            return;
        }
        self.view(ui, p);
        self.modals(ui.ctx(), p);
    }

    fn drives(&mut self, ui: &mut Ui, p: Palette) {
        ui.horizontal_wrapped(|ui| {
            for v in procwatch_platform::volumes() {
                let used = v.total.saturating_sub(v.free);
                let share = if v.total > 0 { used as f32 / v.total as f32 } else { 0.0 };
                let label = format!("{} {}", v.root.display(), v.label);
                let r = crate::theme::panel_around(ui, 10.0, p, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        ui.label(RichText::new(label).color(p.text));
                        let (bar, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                        ui.painter().rect_filled(bar, 3.0, p.hover);
                        // By space left, not by percent: what the OS and apps need (updates, swap,
                        // temp files, caches) is a size, so 200 GB free on a 1 TB drive is fine though
                        // it's 78% used, and 6 GB free is tight on any drive. Red under 10 GB, amber
                        // under 50 GB (one large OS update alone can want ~20 GB, and caches grow);
                        // otherwise neutral, so a warning colour never doubles as the theme's accent.
                        const GB: u64 = 1 << 30;
                        let fill = if v.free < 10 * GB {
                            Color32::from_rgb(0xD9, 0x5C, 0x4A)
                        } else if v.free < 50 * GB {
                            Color32::from_rgb(0xE0, 0xA3, 0x3A)
                        } else {
                            p.muted
                        };
                        ui.painter().rect_filled(
                            Rect::from_min_size(bar.min, Vec2::new(bar.width() * share, bar.height())),
                            3.0,
                            fill,
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} free of {}",
                                format::gigabytes(v.free),
                                format::gigabytes(v.total)
                            ))
                            .size(12.0)
                            .color(p.muted),
                        );
                    });
                });
                if r.interact(Sense::click()).on_hover_text("Scan this drive").clicked() {
                    self.start(v.root.clone(), ui.ctx());
                }
            }
            if crate::widgets::access::button(ui, "Choose folder…").clicked() {
                let slot = self.picked.clone();
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    *slot.lock().unwrap() = procwatch_platform::pick_folder();
                    ctx.request_repaint();
                });
            }
        });
    }

    fn items(&mut self) -> (Vec<Item>, u64) {
        let guard = self.result.lock().unwrap();
        let Some(here) = guard.as_ref().and_then(|r| r.at(&self.path)) else { return (Vec::new(), 0) };
        let mut v: Vec<Item> = here
            .folders
            .iter()
            .map(|f| Item { name: f.name.to_string(), bytes: f.bytes, files: f.files, folder: true, summary: false })
            .collect();
        if here.small_folders > 0 {
            v.push(Item {
                name: format!("{} small folders", here.small_folders),
                bytes: here.small_bytes,
                files: 0,
                folder: true,
                summary: true,
            });
        }
        let total = here.bytes;
        let own = here.own_bytes;
        drop(guard);
        // Files are read when the folder is opened; show the largest, sum the rest.
        let dir = self.current_dir();
        if self.files.as_ref().is_none_or(|(p, _)| *p != self.path) {
            self.files = dir.map(|d| (self.path.clone(), files(&d)));
        }
        if let Some((_, fs)) = &self.files {
            const SHOWN: usize = 50;
            for (n, b) in fs.iter().take(SHOWN) {
                v.push(Item { name: n.clone(), bytes: *b, files: 1, folder: false, summary: false });
            }
            if fs.len() > SHOWN {
                let rest: u64 = fs[SHOWN..].iter().map(|f| f.1).sum();
                v.push(Item {
                    name: format!("{} other files", fs.len() - SHOWN),
                    bytes: rest,
                    files: (fs.len() - SHOWN) as u64,
                    folder: false,
                    summary: true,
                });
            }
        } else if own > 0 {
            v.push(Item { name: "files".into(), bytes: own, files: 0, folder: false, summary: true });
        }
        v.sort_by_key(|i| std::cmp::Reverse(i.bytes));
        (v, total)
    }

    fn view(&mut self, ui: &mut Ui, p: Palette) {
        let (items, total) = self.items();
        // Breadcrumb: root › folder › folder, each clickable.
        ui.horizontal_wrapped(|ui| {
            let root = self.root.as_ref().map(|r| r.display().to_string()).unwrap_or_default();
            if ui.link(RichText::new(root).color(p.text)).clicked() {
                self.path.clear();
            }
            let mut cut = None;
            for (i, n) in self.path.iter().enumerate() {
                ui.label(RichText::new("›").color(p.muted));
                if ui.link(RichText::new(&**n).color(p.text)).clicked() {
                    cut = Some(i + 1);
                }
            }
            if let Some(c) = cut {
                self.path.truncate(c);
            }
            ui.label(RichText::new(format!("  {}", format::gigabytes(total))).color(p.muted));
            if crate::widgets::access::button(ui, "Rescan").clicked() {
                if let Some(r) = self.root.clone() {
                    self.start(r, ui.ctx());
                }
            }
        });
        ui.add_space(6.0);
        let avail = ui.available_size();
        let list_w = (avail.x * 0.45).max(320.0).min(avail.x);
        let mut open = None;
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(list_w, avail.y), egui::Layout::top_down(egui::Align::Min), |ui| {
                use crate::widgets::scroll;
                let area = egui::ScrollArea::vertical().id_salt("disk-list").auto_shrink([false, false]);
                scroll::area(ui, area, scroll::Arrows::Rows, |ui| {
                    for (i, it) in items.iter().enumerate() {
                        let share = if total > 0 { it.bytes as f32 / total as f32 } else { 0.0 };
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(ui.available_width(), 28.0), Sense::click());
                        if i == 0 {
                            crate::widgets::keys::start_at(&resp);
                        }
                        crate::widgets::controls::hover_fill(ui, rect, &resp, false, p);
                        let bar = Rect::from_min_size(
                            rect.left_bottom() - Vec2::new(0.0, 3.0),
                            Vec2::new(rect.width() * share, 2.0),
                        );
                        ui.painter().rect_filled(bar, 1.0, if it.folder { p.accent } else { p.muted });
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let icon = if it.folder && !it.summary { "› " } else { "  " };
                        ui.painter().text(
                            rect.left_center() + Vec2::new(4.0, -2.0),
                            egui::Align2::LEFT_CENTER,
                            format!("{icon}{}", it.name),
                            font.clone(),
                            if it.summary { p.muted } else { p.text },
                        );
                        ui.painter().text(
                            rect.right_center() + Vec2::new(-4.0, -2.0),
                            egui::Align2::RIGHT_CENTER,
                            format!("{}  {:>3.0}%", format::gigabytes(it.bytes), share * 100.0),
                            font,
                            p.muted,
                        );
                        if resp.clicked() && it.folder && !it.summary {
                            open = Some(it.name.clone());
                        }
                        if !it.summary {
                            // Rows take focus (Tab, arrows); Enter opens a folder (egui reports it
                            // as a click), Delete asks before moving it to the Recycle Bin.
                            if resp.has_focus()
                                && crate::widgets::keys::free(ui.ctx())
                                && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete))
                            {
                                self.confirm = Some(it.clone());
                            }
                            self.item_menu(&resp, it);
                        }
                    }
                });
            });
            ui.add_space(12.0);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), avail.y - 4.0), Sense::hover());
            if let Some(n) = treemap(ui, rect, &items, total, p) {
                open = Some(n);
            }
        });
        if let Some(n) = open {
            self.path.push(n.into_boxed_str());
        } else if !self.path.is_empty()
            && crate::widgets::keys::free(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
        {
            // Backspace goes up a folder, as in Explorer.
            self.path.pop();
        }
    }

    fn item_menu(&mut self, resp: &egui::Response, it: &Item) {
        let Some(dir) = self.current_dir() else { return };
        let path = dir.join(&it.name);
        crate::widgets::keys::row_menu(resp, |ui| {
            if crate::widgets::access::button(ui, "Open in Explorer").clicked() {
                let _ = procwatch_platform::process_control().reveal(&path);
            }
            if ui.add(egui::Button::new("Delete (to Recycle Bin)…").shortcut_text("Delete")).clicked() {
                self.confirm = Some(it.clone());
            }
        });
    }

    fn modals(&mut self, ctx: &egui::Context, p: Palette) {
        if let Some(it) = self.confirm.clone() {
            let what = if it.folder { format!("the folder {} and everything in it", it.name) } else { it.name.clone() };
            let decided = crate::widgets::dialog::confirm(
                ctx,
                "disk-delete",
                p,
                &format!("Move {what} to the Recycle Bin?"),
                &format!(
                    "{}. You can restore it from there. Programs that need it may stop working.",
                    format::gigabytes(it.bytes)
                ),
                "Move to Recycle Bin",
                None,
            );
            if let Some(go) = decided {
                self.confirm = None;
                if go {
                    if let Some(dir) = self.current_dir() {
                        let (tree, msg, parent, ctx) =
                            (self.result.clone(), self.message.clone(), self.path.clone(), ctx.clone());
                        std::thread::spawn(move || {
                            match procwatch_platform::recycle(&dir.join(&it.name)) {
                                Ok(()) => {
                                    if let Some(t) = tree.lock().unwrap().as_mut() {
                                        t.remove(&parent, it.folder.then_some(it.name.as_str()), it.bytes, it.files);
                                    }
                                }
                                Err(procwatch_core::actions::ActionError::Cancelled) => {}
                                Err(e) => *msg.lock().unwrap() = Some(format!("Couldn't delete {}. {e}", it.name)),
                            }
                            ctx.request_repaint();
                        });
                        self.files = None;
                    }
                }
            }
        }
        let msg = self.message.lock().unwrap().clone();
        if let Some(m) = msg {
            if crate::widgets::dialog::notice(ctx, "disk-message", p, None, &m, None).is_some() {
                *self.message.lock().unwrap() = None;
            }
        }
    }
}

/// Squarified treemap of `items` in `rect`; returns the folder clicked, if any.
fn treemap(ui: &Ui, rect: Rect, items: &[Item], total: u64, p: Palette) -> Option<String> {
    let shown: Vec<&Item> = items.iter().filter(|i| i.bytes > 0).collect();
    if shown.is_empty() || total == 0 || rect.width() < 40.0 || rect.height() < 40.0 {
        return None;
    }
    let sum: f64 = shown.iter().map(|i| i.bytes as f64).sum();
    let area = (rect.width() * rect.height()) as f64;
    let sizes: Vec<f64> = shown.iter().map(|i| i.bytes as f64 / sum * area).collect();
    let mut rects = Vec::new();
    squarify(&sizes, rect, &mut rects);
    // Not under a dialog or menu: clicking in one would open the folder behind it.
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| ui.rect_contains_pointer(rect));
    let clicked = ui.input(|i| i.pointer.primary_clicked());
    let mut out = None;
    for (r, it) in rects.iter().zip(&shown) {
        let r = r.shrink(1.0);
        let hover = pointer.is_some_and(|pt| r.contains(pt));
        let base = if it.folder { p.accent } else { p.muted };
        let fill = if it.summary { p.hover } else { base.gamma_multiply(if hover { 0.55 } else { 0.35 }) };
        ui.painter().rect_filled(r, 3.0, fill);
        if r.width() > 60.0 && r.height() > 30.0 {
            let font = egui::FontId::proportional(12.0);
            let mut job = egui::text::LayoutJob::simple_singleline(it.name.clone(), font.clone(), p.text);
            job.wrap = egui::text::TextWrapping::truncate_at_width(r.width() - 10.0);
            let g = ui.painter().layout_job(job);
            ui.painter().galley(r.left_top() + Vec2::new(5.0, 4.0), g, p.text);
            ui.painter().text(
                r.left_top() + Vec2::new(5.0, 20.0),
                egui::Align2::LEFT_TOP,
                format::gigabytes(it.bytes),
                font,
                p.muted,
            );
        }
        if hover && clicked && it.folder && !it.summary {
            out = Some(it.name.clone());
        }
    }
    out
}

/// Squarified layout (Bruls, Huizing, van Wijk): rows along the shorter side, keeping boxes close
/// to square. `sizes` are areas, largest first.
fn squarify(sizes: &[f64], rect: Rect, out: &mut Vec<Rect>) {
    if sizes.is_empty() {
        return;
    }
    let short = rect.width().min(rect.height()) as f64;
    let worst = |row: &[f64]| {
        let s: f64 = row.iter().sum();
        let (mx, mn) = row.iter().fold((0f64, f64::MAX), |(a, b), &x| (a.max(x), b.min(x)));
        ((short * short * mx) / (s * s)).max((s * s) / (short * short * mn))
    };
    let mut n = 1;
    while n < sizes.len() && worst(&sizes[..n + 1]) <= worst(&sizes[..n]) {
        n += 1;
    }
    let row = &sizes[..n];
    let s: f64 = row.iter().sum();
    let thick = (s / short) as f32;
    let horizontal = rect.width() >= rect.height();
    let mut offset = 0.0f32;
    for &a in row {
        let len = (a / s * short) as f32;
        out.push(if horizontal {
            Rect::from_min_size(Pos2::new(rect.left(), rect.top() + offset), Vec2::new(thick, len))
        } else {
            Rect::from_min_size(Pos2::new(rect.left() + offset, rect.top()), Vec2::new(len, thick))
        });
        offset += len;
    }
    let rest = if horizontal {
        Rect::from_min_max(Pos2::new(rect.left() + thick, rect.top()), rect.max)
    } else {
        Rect::from_min_max(Pos2::new(rect.left(), rect.top() + thick), rect.max)
    };
    squarify(&sizes[n..], rest, out);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Catches the squarified layout overlapping or leaving gaps, which shows wrong proportions.
    #[test]
    fn treemap_fills_the_rect_without_overlap() {
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let sizes: Vec<f64> = [50.0, 25.0, 12.0, 8.0, 3.0, 2.0].iter().map(|s| s / 100.0 * 240_000.0).collect();
        let mut out = Vec::new();
        squarify(&sizes, rect, &mut out);
        assert_eq!(out.len(), sizes.len());
        let total: f32 = out.iter().map(|r| r.area()).sum();
        assert!((total - rect.area()).abs() < 1.0, "{total}");
        for (r, s) in out.iter().zip(&sizes) {
            assert!((r.area() as f64 - s).abs() < 2.0);
            assert!(rect.expand(0.01).contains_rect(*r));
        }
        for (i, a) in out.iter().enumerate() {
            for b in &out[i + 1..] {
                assert!(a.intersect(*b).area() < 0.5, "{a:?} overlaps {b:?}");
            }
        }
    }
}
