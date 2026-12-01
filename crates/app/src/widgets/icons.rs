//! Program icons for process lists. Read on a background thread (a shell lookup can take a few
//! milliseconds, and a list has a hundred programs), each exe once, kept as a small texture. One
//! cache for the whole app, so every list showing a program reuses its icon.
use egui::{Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

static SHARED: Mutex<Option<Icons>> = Mutex::new(None);

/// The icon to draw for a program (`exe`; none for a protected process), from the app-wide cache.
/// `None` while it's still being read (it appears a frame later).
pub fn icon(ctx: &Context, exe: Option<&Path>) -> Option<egui::TextureId> {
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
