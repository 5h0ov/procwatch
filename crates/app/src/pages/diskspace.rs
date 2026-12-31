//! Disk space: pick a drive or folder, scan it, and see what takes the space as a list and a
//! treemap. Folders open on click; anything can go to the Recycle Bin (after asking).
use crate::format;
use crate::theme::Palette;
use crate::widgets::loader::Loader;
use crate::widgets::{text, tip};
use egui::{Color32, Pos2, Rect, RichText, Sense, Ui, Vec2};
use procwatch_core::diskscan::{files, scan, small_folders, File, Folder, Progress};
use procwatch_platform::Volume;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Free space changes while files are written; re-read the drives this often.
const DRIVES_EVERY: Duration = Duration::from_secs(5);

/// Folders, and files, listed one by one; more than this can't be looked through anyway, and would make
/// the page slow (Windows' WinSxS has 20,000 folders).
const SHOWN: usize = 2000;

/// One thing in the current folder: a subfolder (opens on click) or a file.
#[derive(Clone)]
struct Item {
    name: String,
    /// On this disk.
    bytes: u64,
    /// The size of what's only online.
    online: u64,
    files: u64,
    folder: bool,
    /// Nothing in it could be read, so its size isn't known.
    unread: bool,
    /// Entries for several things ("N smaller files"): shown, not openable or deletable.
    summary: bool,
    /// The largest folders in it, to draw inside its box; only for those with a big one.
    inside: Vec<Item>,
}

impl Item {
    /// With the folders inside it, and inside those, down to `least` bytes and `levels` deep.
    fn folder(f: &Folder, least: u64, levels: u8) -> Self {
        let deeper = levels > 0 && f.bytes >= least;
        let inside = f.folders.iter().take(if deeper { 40 } else { 0 });
        Self {
            name: f.name.to_string(),
            bytes: f.bytes,
            online: f.online,
            files: f.files,
            folder: true,
            unread: f.skipped > 0 && f.files == 0 && f.folders.is_empty() && f.small_folders == 0,
            summary: false,
            inside: inside.map(|c| Self::folder(c, least, levels - 1)).collect(),
        }
    }

    fn summary(name: String, folder: bool, bytes: u64, online: u64) -> Self {
        Self { name, bytes, online, files: 0, folder, unread: false, summary: true, inside: Vec::new() }
    }

    /// Its size and share of `total`.
    fn size(&self, total: u64) -> String {
        match self.bytes {
            _ if self.unread => "Couldn't be read".into(),
            0 => "0 KB".into(),
            b => format!("{}  {:>4}", format::gigabytes(b), share_text(b, total)),
        }
    }

    fn opens(&self) -> bool {
        self.folder && !self.summary
    }
}

/// A finished scan. A whole drive takes about 10 MB, so each drive's last one is kept while procwatch
/// is open; nothing is written to disk.
struct Scanned {
    root: PathBuf,
    /// Its name and size when the root is a drive: another USB stick can get the same letter.
    drive: Option<(String, u64)>,
    /// What the drive said was used, when the root is one.
    used: Option<u64>,
    folder: Folder,
    /// Bytes counted more than once (see `Progress::repeated`).
    repeated: u64,
    /// Something was deleted since: a repeated file may still be there under another name.
    changed: bool,
    at: Instant,
}

/// A scan under way.
struct Running {
    progress: Arc<Progress>,
    done: Arc<AtomicBool>,
    started: Instant,
}

#[derive(Default)]
pub struct DiskSpacePage {
    drives: Loader<Vec<Volume>>,
    root: Option<PathBuf>,
    running: Option<Running>,
    scans: Arc<Mutex<Vec<Scanned>>>,
    /// Path from the scanned root to the folder being viewed.
    path: Vec<Box<str>>,
    /// Files of the folder being viewed (with its path), read when it's opened.
    files: Option<(Vec<Box<str>>, Vec<File>)>,
    /// Something was deleted: read `files` again.
    stale: Arc<AtomicBool>,
    /// The folder whose small folders were last asked for.
    filling: Option<PathBuf>,
    picked: Arc<Mutex<Option<PathBuf>>>,
    confirm: Option<Item>,
    message: Arc<Mutex<Option<String>>>,
    /// Scan this when the page opens (`--open diskspace=<folder>`).
    pub first: Option<PathBuf>,
}

impl DiskSpacePage {
    pub fn leave(&mut self) {
        self.drives.leave();
    }

    fn start(&mut self, root: PathBuf, ctx: &egui::Context) {
        self.go_to(root.clone());
        let (progress, done) = (Arc::new(Progress::default()), Arc::new(AtomicBool::new(false)));
        self.running = Some(Running { progress: progress.clone(), done: done.clone(), started: Instant::now() });
        let (scans, ctx) = (self.scans.clone(), ctx.clone());
        std::thread::spawn(move || {
            let drive = procwatch_platform::volumes().into_iter().find(|v| v.root == root);
            let folder = scan(&root, &progress, procwatch_platform::disk_source());
            let used = drive.as_ref().map(|v| v.total.saturating_sub(v.free));
            let drive = drive.map(|v| (v.label, v.total));
            let mut scans = scans.lock().unwrap();
            // Checked with `scans` held, so a scan cancelled for a newer one can't replace it.
            if !progress.cancel.load(Ordering::Relaxed) {
                let repeated = progress.repeated.load(Ordering::Relaxed);
                // Of folders that aren't drives, only the last is kept.
                scans.retain(|s| s.root != root && s.drive.is_some());
                scans.push(Scanned { root, drive, used, folder, repeated, changed: false, at: Instant::now() });
            }
            drop(scans);
            done.store(true, Ordering::Release);
            ctx.request_repaint();
        });
    }

    /// Shows `root` from its top, stopping any scan under way.
    fn go_to(&mut self, root: PathBuf) {
        if let Some(r) = self.running.take() {
            // With `scans` held: see `start`.
            let _scans = self.scans.lock().unwrap();
            r.progress.cancel.store(true, Ordering::Relaxed);
        }
        self.root = Some(root);
        self.path.clear();
        self.files = None;
        self.filling = None;
    }

    /// When `root` was last scanned, if that's kept.
    fn scanned(&self) -> Option<Instant> {
        self.scans.lock().unwrap().iter().find(|s| Some(&s.root) == self.root.as_ref()).map(|s| s.at)
    }

    fn current_dir(&self) -> Option<PathBuf> {
        let mut p = self.root.clone()?;
        for n in &self.path {
            p.push(&**n);
        }
        Some(p)
    }

    pub fn ui(&mut self, ui: &mut Ui, p: Palette) {
        let picked = self.picked.lock().unwrap().take().or(self.first.take());
        if let Some(path) = picked {
            self.start(path, ui.ctx());
        }
        text::title(ui, "Disk space", p);
        ui.add_space(8.0);
        self.drives(ui, p);
        ui.add_space(10.0);

        self.running.take_if(|r| r.done.load(Ordering::Acquire));
        if let Some(Running { progress, started, .. }) = &self.running {
            let mut cancel = false;
            ui.horizontal(|ui| {
                text::spinner(ui, p);
                ui.label(
                    RichText::new(format!(
                        "Scanning {} — {} files, {} so far ({:.0} s)",
                        self.root.as_ref().map(|r| r.display().to_string()).unwrap_or_default(),
                        format::thousands(progress.files.load(Ordering::Relaxed)),
                        format::gigabytes(progress.bytes.load(Ordering::Relaxed)),
                        started.elapsed().as_secs_f64()
                    ))
                    .color(p.muted),
                );
                cancel = crate::widgets::access::button(ui, "Cancel").clicked();
            });
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            if cancel {
                // Back to this root's last scan, if there is one.
                let root = self.root.clone().unwrap_or_default();
                self.go_to(root);
            }
            return;
        }
        if self.scanned().is_none() {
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
        // Read off the UI thread: a sleeping or failing drive can take seconds to answer.
        self.drives.ensure(ui.ctx(), "procwatch-drives", DRIVES_EVERY, || procwatch_platform::volumes);
        let drives = self.drives.get().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            for v in drives {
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
                let last = {
                    let scans = self.scans.lock().unwrap();
                    let same = |s: &&Scanned| s.root == v.root && s.drive == Some((v.label.clone(), v.total));
                    scans.iter().find(same).map(|s| s.at)
                };
                let hint = match last {
                    Some(at) => format!("Show the last scan ({})", format::ago(Some(at.elapsed()))),
                    None => "Scan this drive".into(),
                };
                if r.interact(Sense::click()).on_hover_text(hint).clicked() {
                    match last {
                        Some(_) => self.go_to(v.root.clone()),
                        None => self.start(v.root.clone(), ui.ctx()),
                    }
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

    /// What's in the folder being viewed, its size here, and the size of what's only online.
    fn items(&mut self, ctx: &egui::Context) -> (Vec<Item>, u64, u64) {
        if self.stale.swap(false, Ordering::Relaxed) {
            self.files = None;
        }
        let guard = self.scans.lock().unwrap();
        let scan = guard.iter().find(|s| Some(&s.root) == self.root.as_ref());
        let Some(here) = scan.and_then(|s| s.folder.at(&self.path)) else { return (Vec::new(), 0, 0) };
        let (total, online, small) = (here.bytes, here.online, here.small_folders);
        let mut v: Vec<Item> = here.folders.iter().take(SHOWN).map(|f| Item::folder(f, total / 50, 3)).collect();
        let more = here.folders.iter().skip(SHOWN);
        let more = more.fold((0, 0, 0), |(n, bytes, online), f| (n + 1, bytes + f.bytes, online + f.online));
        if small > 0 {
            v.push(Item::summary(format!("Reading {small} small folders…"), true, here.small_bytes, 0));
        }
        if more.0 > 0 {
            v.push(Item::summary(format!("{} smaller folders", format::thousands(more.0)), true, more.1, more.2));
        }
        let dir = self.current_dir().unwrap_or_default();
        if small > 0 && self.filling.as_ref() != Some(&dir) {
            let kept = here.folders.iter().map(|f| (&*f.name).into()).collect();
            let (scans, path, at) = (self.scans.clone(), self.path.clone(), scan.map(|s| s.at));
            self.filling = Some(dir.clone());
            let (dir, ctx) = (dir.clone(), ctx.clone());
            std::thread::spawn(move || {
                let found = small_folders(&dir, &kept, procwatch_platform::disk_source());
                if let Some(s) = scans.lock().unwrap().iter_mut().find(|s| Some(s.at) == at) {
                    s.folder.fill(&path, found);
                }
                ctx.request_repaint();
            });
        }
        drop(guard);
        // Files are read when the folder is opened.
        if self.files.as_ref().is_none_or(|(p, _)| *p != self.path) {
            self.files = Some((self.path.clone(), files(&dir, procwatch_platform::disk_source())));
        }
        if let Some((_, fs)) = &self.files {
            v.extend(fs.iter().take(SHOWN).map(|f| Item {
                name: f.name.clone(),
                bytes: f.bytes,
                online: f.online,
                files: 1,
                folder: false,
                unread: false,
                summary: false,
                inside: Vec::new(),
            }));
            if fs.len() > SHOWN {
                let rest = &fs[SHOWN..];
                let (bytes, online) = (rest.iter().map(|f| f.bytes).sum(), rest.iter().map(|f| f.online).sum());
                v.push(Item::summary(
                    format!("{} smaller files", format::thousands(rest.len() as u64)),
                    false,
                    bytes,
                    online,
                ));
            }
        }
        // What's lumped together comes last, whatever it adds up to.
        v.sort_by_key(|i| (i.summary, std::cmp::Reverse((i.bytes, i.online))));
        (v, total, online)
    }

    fn view(&mut self, ui: &mut Ui, p: Palette) {
        let (items, total, online) = self.items(ui.ctx());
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
            let parts = items.iter().map(|i| i.bytes).sum();
            let admin = self.size_line(ui, parts, total, online, p);
            if crate::widgets::access::button(ui, "Rescan").clicked() {
                if let Some(r) = self.root.clone() {
                    self.start(r, ui.ctx());
                }
            }
            if admin {
                // Comes back to this page and scans the same thing again.
                let root = self.root.clone().unwrap_or_default();
                crate::pages::settings::restart_as_admin_button(ui, &format!("diskspace={}", root.display()));
            }
        });
        ui.add_space(6.0);
        let avail = ui.available_size();
        let list_w = (avail.x * 0.45).max(320.0).min(avail.x);
        let dir = self.current_dir().unwrap_or_default();
        let mut open: Vec<String> = Vec::new();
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
                        // Thousands of rows: only those in view are worth laying out.
                        if !ui.is_rect_visible(rect) && !resp.has_focus() {
                            continue;
                        }
                        crate::widgets::controls::hover_fill(ui, rect, &resp, false, p);
                        let bar = Rect::from_min_size(
                            rect.left_bottom() - Vec2::new(0.0, 3.0),
                            Vec2::new(rect.width() * share, 2.0),
                        );
                        ui.painter().rect_filled(bar, 1.0, if it.folder { p.accent } else { p.muted });
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let mut size = it.size(total);
                        if it.online > 0 {
                            size = format!("{} online only  ·  {size}", format::gigabytes(it.online));
                        }
                        let size = ui.painter().text(
                            rect.right_center() + Vec2::new(-4.0, -2.0),
                            egui::Align2::RIGHT_CENTER,
                            size,
                            font.clone(),
                            p.muted,
                        );
                        let icon = if it.opens() { "› " } else { "  " };
                        let color = if it.summary { p.muted } else { p.text };
                        let name =
                            one_line(ui, format!("{icon}{}", it.name), font, color, size.left() - rect.left() - 16.0);
                        let cut = name.elided;
                        let at = rect.left_center() + Vec2::new(4.0, -2.0 - name.size().y / 2.0);
                        ui.painter().galley(at, name, color);
                        let resp = if cut { tip::tip_ui(resp, |ui| about(ui, it, &dir, total, p)) } else { resp };
                        if resp.clicked() && it.opens() {
                            open = vec![it.name.clone()];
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
            if let Some(path) = treemap(ui, rect, &items, &dir, total, p) {
                open = path;
            }
        });
        if !open.is_empty() {
            self.path.extend(open.into_iter().map(String::into_boxed_str));
        } else if !self.path.is_empty()
            && crate::widgets::keys::free(ui.ctx())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
        {
            // Backspace goes up a folder, as in Explorer.
            self.path.pop();
        }
    }

    /// The size of the folder being viewed and how much of the drive isn't in it, with the details in a
    /// tooltip. `parts` is the folder's items added up. Returns whether administrator rights would show more.
    fn size_line(&self, ui: &mut Ui, parts: u64, total: u64, online: u64, p: Palette) -> bool {
        let scans = self.scans.lock().unwrap();
        let Some(s) = scans.iter().find(|s| Some(&s.root) == self.root.as_ref()) else { return false };
        let top = self.path.is_empty();
        let caps = procwatch_platform::caps();
        let unread = if top { s.folder.skipped } else { 0 };
        let admin = unread > 0 && caps.can_elevate && !caps.elevated;
        // Not after a delete: it's what was used at the time of the scan.
        let used = s.used.filter(|u| top && !s.changed && u.saturating_sub(total) > 1 << 30);
        let folders = format!("{} {}", format::thousands(unread), if unread == 1 { "folder" } else { "folders" });

        // Repeated files make it unclear what a delete freed.
        let about = if s.changed && s.repeated > 0 { "about " } else { "" };
        let mut line = format!("  {about}{}", format::gigabytes(total));
        if let Some(used) = used {
            line += &format!("  ·  {} not shown", format::gigabytes(used - total));
        } else if unread > 0 {
            line += &format!("  ·  {folders} not read");
        }
        let label = ui.label(RichText::new(line).color(p.muted));
        tip::tip_ui(label, |ui| {
            let mut t = tip::Rich::new(ui, p)
                .title(&format!("{about}{} on this disk", format::gigabytes(total)))
                .sub(&format!("Scanned {}", format::ago(Some(s.at.elapsed()))));
            if let Some(used) = used {
                t = t
                    .heading(&format!("Not shown: {}", format::gigabytes(used - total)))
                    .bullet(&format!("The drive has {} in use", format::gigabytes(used)))
                    .bullet("The system keeps some of it for itself");
            } else if unread > 0 {
                t = t.heading("Not shown");
            }
            if unread > 0 {
                let why = if admin { "need administrator rights" } else { "couldn't be read" };
                t = t.bullet(&format!("{folders} {why}"));
            }
            if online > 0 {
                t = t.heading("Online only").bullet(&format!("{}, takes no space here", format::gigabytes(online)));
            }
            let more = parts.saturating_sub(total);
            if more > total / 100 {
                t.heading("Shared files")
                    .bullet(&format!("The items add up to {} more", format::gigabytes(more)))
                    .bullet("Some files are in several folders but stored once");
            }
        });
        admin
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
            let mut detail = format!(
                "{}. You can restore it from there. Programs that need it may stop working.",
                format::gigabytes(it.bytes)
            );
            if it.online > 0 {
                detail = format!(
                    "{} of it is only online: deleting it here can delete it there too, and it may not go through \
                     the Recycle Bin. The rest ({}) can be restored from there.",
                    format::gigabytes(it.online),
                    format::gigabytes(it.bytes)
                );
            }
            let decided = crate::widgets::dialog::confirm(
                ctx,
                "disk-delete",
                p,
                &format!("Move {what} to the Recycle Bin?"),
                &detail,
                "Move to Recycle Bin",
                None,
            );
            if let Some(go) = decided {
                self.confirm = None;
                if go {
                    if let Some(dir) = self.current_dir() {
                        let (tree, msg, parent, ctx) =
                            (self.scans.clone(), self.message.clone(), self.path.clone(), ctx.clone());
                        let (stale, drives) = (self.stale.clone(), self.drives.reload());
                        // The scan it was in: by the time it's deleted another may be showing, or a newer
                        // one of the same drive, which has already seen it go.
                        let scanned = self.scanned();
                        std::thread::spawn(move || {
                            match procwatch_platform::recycle(&dir.join(&it.name)) {
                                Ok(()) => {
                                    if let Some(s) = tree.lock().unwrap().iter_mut().find(|s| Some(s.at) == scanned) {
                                        let folder = it.folder.then_some(it.name.as_str());
                                        s.folder.remove(&parent, folder, it.bytes, it.online, it.files);
                                        s.changed = true;
                                    }
                                    // Only now is it gone from the folder.
                                    stale.store(true, Ordering::Relaxed);
                                    drives.request();
                                }
                                Err(procwatch_core::actions::ActionError::Cancelled) => {}
                                Err(e) => *msg.lock().unwrap() = Some(format!("Couldn't delete {}. {e}", it.name)),
                            }
                            ctx.request_repaint();
                        });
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

/// "12%", or "<1%" rather than a "0%" that looks like nothing.
fn share_text(bytes: u64, total: u64) -> String {
    let percent = bytes as f64 / total.max(1) as f64 * 100.0;
    if bytes > 0 && percent < 1.0 {
        "<1%".into()
    } else {
        format!("{percent:.0}%")
    }
}

/// `text` on one line, cut with … when it's wider than `width`.
fn one_line(ui: &Ui, text: String, font: egui::FontId, color: Color32, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text, font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// The tooltip of `it`, which is in the folder `dir` (`total` bytes).
fn about(ui: &mut Ui, it: &Item, dir: &Path, total: u64, p: Palette) {
    let mut t = tip::Rich::new(ui, p).title(&it.name);
    if !it.summary {
        t = t.sub(&dir.display().to_string());
    }
    let size = format::gigabytes(it.bytes);
    t = t.bullet(&match it.unread {
        true => "Couldn't be read".into(),
        false => format!("{size}, {} of this folder", share_text(it.bytes, total)),
    });
    if it.online > 0 {
        t = t.bullet(&format!("{} online only", format::gigabytes(it.online)));
    }
    if it.folder && it.files > 0 {
        t = t.bullet(&format!("{} {}", format::thousands(it.files), if it.files == 1 { "file" } else { "files" }));
    }
    if it.opens() {
        t.sub("Click to open");
    }
}

/// A box of the treemap: `item` is one of the folder's own items, or a folder inside another box.
struct Cell<'a> {
    rect: Rect,
    item: &'a Item,
    /// The box around it, by its place in the list.
    parent: Option<usize>,
    depth: usize,
}

/// Lays out `items` in `rect`, leaving room for `rest` bytes that get no box.
fn boxes<'a>(items: &'a [Item], rest: u64, rect: Rect, parent: Option<usize>, out: &mut Vec<Cell<'a>>) {
    let depth = parent.map_or(0, |i| out[i].depth + 1);
    let shown: Vec<&Item> = items.iter().filter(|i| i.bytes > 0).collect();
    let sum = shown.iter().map(|i| i.bytes).sum::<u64>() + rest;
    let area = (rect.width() * rect.height()) as f64;
    let mut sizes: Vec<(f64, Option<&Item>)> =
        shown.into_iter().map(|i| (i.bytes as f64 / sum as f64 * area, Some(i))).collect();
    if rest > 0 {
        sizes.push((rest as f64 / sum as f64 * area, None));
    }
    sizes.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut rects = Vec::new();
    squarify(&sizes.iter().map(|s| s.0).collect::<Vec<_>>(), rect, &mut rects);
    for (rect, (_, item)) in rects.into_iter().zip(sizes) {
        if let Some(item) = item {
            out.push(Cell { rect: rect.shrink(1.0), item, parent, depth });
        }
    }
}

/// Squarified treemap of `items` (in the folder `dir`) in `rect`, with the folders inside the big ones.
/// Returns the path from `dir` to the folder clicked, if any.
fn treemap(ui: &Ui, rect: Rect, items: &[Item], dir: &Path, total: u64, p: Palette) -> Option<Vec<String>> {
    /// Room for a big box's own name and size above what's inside it.
    const HEADER: f32 = 38.0;
    if total == 0 || rect.width() < 40.0 || rect.height() < 40.0 {
        return None;
    }
    let mut cells = Vec::new();
    boxes(items, 0, rect, None, &mut cells);
    let mut i = 0;
    // Grows as it goes: the boxes put in one are looked at too.
    while i < cells.len() {
        let (r, it) = (cells[i].rect, cells[i].item);
        if !it.inside.is_empty() && r.width() > 90.0 && r.height() > 80.0 {
            let inner = Rect::from_min_max(r.min + Vec2::new(4.0, HEADER), r.max - Vec2::splat(4.0));
            let boxed: u64 = it.inside.iter().map(|i| i.bytes).sum();
            boxes(&it.inside, it.bytes.saturating_sub(boxed), inner, Some(i), &mut cells);
        }
        i += 1;
    }
    // Not under a dialog or menu: clicking in one would open the folder behind it.
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|_| ui.rect_contains_pointer(rect));
    // The last one: boxes inside others come after them.
    let hit = pointer.and_then(|pt| cells.iter().rposition(|c| c.rect.contains(pt)));
    for (i, c) in cells.iter().enumerate() {
        let (r, it) = (c.rect, c.item);
        let base = if it.folder { p.accent } else { p.muted };
        let fill = match c.depth {
            _ if it.summary => p.hover,
            _ if hit == Some(i) => base.gamma_multiply(0.55),
            0 => base.gamma_multiply(0.35),
            // Lighter and darker in turn, so each level stands out and names stay readable.
            d if d % 2 == 0 => p.bg.to_opaque().gamma_multiply(0.4),
            _ => base.gamma_multiply(0.25),
        };
        ui.painter().rect_filled(r, 3.0, fill);
        if r.width() < 44.0 || r.height() < 20.0 {
            continue;
        }
        let font = egui::FontId::proportional(12.0);
        let two = r.height() >= 38.0;
        let name = one_line(ui, it.name.clone(), font.clone(), p.text, r.width() - 10.0);
        let y = if two { 4.0 } else { (r.height() - name.size().y) / 2.0 };
        ui.painter().galley(r.left_top() + Vec2::new(5.0, y), name, p.text);
        if two {
            let size = one_line(ui, format::gigabytes(it.bytes), font, p.muted, r.width() - 10.0);
            ui.painter().galley(r.left_top() + Vec2::new(5.0, 20.0), size, p.muted);
        }
    }
    let i = hit?;
    let Cell { rect, item, .. } = cells[i];
    // From the folder being viewed down to this one.
    let mut path = vec![item];
    let mut up = cells[i].parent;
    while let Some(i) = up {
        path.insert(0, cells[i].item);
        up = cells[i].parent;
    }
    let (_, above) = path.split_last()?;
    let within = above.iter().fold(dir.to_path_buf(), |d, f| d.join(&f.name));
    let of = above.last().map_or(total, |f| f.bytes);
    let resp = ui.interact(rect, ui.scope_id().with(("disk-box", i)), Sense::hover());
    tip::tip_at_pointer(resp, |ui| about(ui, item, &within, of, p));
    let clicked = item.opens() && ui.input(|i| i.pointer.primary_clicked());
    clicked.then(|| path.iter().map(|i| i.name.clone()).collect())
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

    // Boxes lie inside other boxes. Catches a click opening the outer folder, or the inner one's name
    // in the wrong folder, and a tooltip about a different box than the one pointed at.
    #[test]
    fn the_box_pointed_at_is_the_one_that_opens() {
        let folder = |name: &str, folders| Folder { name: name.into(), bytes: 1 << 30, folders, ..Default::default() };
        let tree = folder("a", vec![folder("b", vec![folder("c", vec![])])]);
        let items = [Item::folder(&tree, 0, 3)];
        let ctx = egui::Context::default();
        let p = crate::theme::default_palette(true, [200, 160, 40]);
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0));
        let (mut opened, mut said) = (None, String::new());
        let press = |pressed| egui::Event::PointerButton {
            pos: rect.center(),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        for frame in 0..40 {
            let events = match frame {
                0 => vec![egui::Event::PointerMoved(rect.center())],
                30 => vec![press(true)],
                31 => vec![press(false)],
                _ => vec![],
            };
            let input = egui::RawInput {
                screen_rect: Some(rect),
                time: Some(frame as f64 * 0.1),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                opened = opened.take().or(treemap(ui, rect, &items, Path::new("root"), 1 << 30, p));
            });
            out.textures_delta.clear();
            if frame == 29 {
                for s in &out.shapes {
                    if let egui::Shape::Text(t) = &s.shape {
                        said += &format!("{}\n", t.galley.text());
                    }
                }
            }
        }
        let within = Path::new("root").join("a").join("b").display().to_string();
        assert!(said.contains(&within) && said.contains("Click to open"), "{said}");
        assert_eq!(opened, Some(["a", "b", "c"].map(String::from).to_vec()));
    }
}
