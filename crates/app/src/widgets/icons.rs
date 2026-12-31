//! Program icons for every list that names programs. Read on a background thread (a shell lookup can take a few
//! milliseconds, and a list has a hundred programs), each exe once, kept as a small texture. One
//! cache for the whole app, so every list showing a program reuses its icon.
use egui::{Color32, Context, RichText, TextureHandle, TextureOptions, Ui};
use procwatch_core::model::Snapshot;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Instant;

static SHARED: Mutex<Option<Icons>> = Mutex::new(None);

/// Where each program seen running is, by name, for lists that only know names (App history, Power,
/// Recorder). Kept after it ends. With the time of the snapshot last looked at.
static SEEN: Mutex<Option<(Instant, HashMap<String, PathBuf>)>> = Mutex::new(None);

/// Notes where the running programs are. Call each frame; does nothing until there's a new snapshot.
pub fn learn(snap: &Snapshot) {
    let mut seen = SEEN.lock().unwrap();
    let (at, map) = seen.get_or_insert_with(|| (snap.taken_at, HashMap::new()));
    if *at == snap.taken_at && !map.is_empty() {
        return;
    }
    *at = snap.taken_at;
    for r in &snap.processes {
        if let Some(exe) = &r.exe_path {
            if !map.contains_key(&r.name) {
                map.insert(r.name.clone(), exe.clone());
            }
        }
    }
}

/// A table cell naming a program: its icon, then `text`.
pub fn cell(ui: &mut Ui, exe: Option<&Path>, text: RichText) {
    super::columns::cell_gap(ui);
    show(ui, exe);
    super::columns::text(ui, text);
}

/// `cell` for a list that only knows the program's name. One that hasn't run since procwatch started
/// gets the generic icon.
pub fn named_cell(ui: &mut Ui, name: &str, color: Color32) {
    let exe = SEEN.lock().unwrap().as_ref().and_then(|(_, m)| m.get(name).cloned());
    cell(ui, exe.as_deref(), RichText::new(name).color(color));
}

/// A program's icon, 16 points (the exe's 32 px icon, so it's sharp on high-DPI screens). A blank of
/// the same size while there's none yet, so names stay aligned.
pub fn show(ui: &mut Ui, exe: Option<&Path>) {
    let size = egui::vec2(16.0, 16.0);
    let (slot, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    if let Some(t) = icon(ui.ctx(), exe) {
        egui::Image::new((t, size)).paint_at(ui, slot);
    }
}

/// The icon to draw for a program (`exe`; none for a protected process), from the app-wide cache.
/// `None` while it's still being read (it appears a frame later).
fn icon(ctx: &Context, exe: Option<&Path>) -> Option<egui::TextureId> {
    let mut shared = SHARED.lock().unwrap();
    let icons = shared.get_or_insert_with(|| Icons::new(ctx));
    icons.poll(ctx);
    icons.get(exe).map(|t| t.id())
}

type Pixels = Option<(u32, u32, Vec<u8>)>;

enum Slot {
    Loading,
    Ready(TextureHandle),
    /// No icon (protected process, or a file without one): the row shows a blank space.
    None,
}

struct Icons {
    cache: HashMap<PathBuf, Slot>,
    ask: Sender<PathBuf>,
    got: Receiver<(PathBuf, Pixels)>,
}

impl Icons {
    fn new(ctx: &Context) -> Self {
        let (ask, todo) = channel::<PathBuf>();
        let (done, got) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for path in todo {
                let px = procwatch_platform::exe_icon(&path);
                if done.send((path, px)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { cache: HashMap::new(), ask, got }
    }

    /// Takes finished icons in as textures (cheap when there are none).
    fn poll(&mut self, ctx: &Context) {
        while let Ok((path, px)) = self.got.try_recv() {
            let slot = match px {
                Some((w, h, rgba)) => {
                    let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                    Slot::Ready(ctx.load_texture(path.display().to_string(), img, TextureOptions::LINEAR))
                }
                None => Slot::None,
            };
            self.cache.insert(path, slot);
        }
    }

    /// The icon for `exe`, asking for it the first time (it shows from the next frame or so).
    /// No exe (a protected process) or an exe without an icon gets the OS's generic program icon,
    /// as in Task Manager.
    fn get(&mut self, exe: Option<&Path>) -> Option<&TextureHandle> {
        let generic = Path::new("");
        let exe = match exe {
            Some(e) if !matches!(self.slot(e), Slot::None) => e,
            _ => generic,
        };
        match self.slot(exe) {
            Slot::Ready(t) => Some(t),
            _ => None,
        }
    }

    fn slot(&mut self, exe: &Path) -> &Slot {
        if !self.cache.contains_key(exe) {
            self.cache.insert(exe.to_path_buf(), Slot::Loading);
            let _ = self.ask.send(exe.to_path_buf());
        }
        &self.cache[exe]
    }
}
