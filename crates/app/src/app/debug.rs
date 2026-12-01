//! Developer tools: `--debug-frames <file>` (frame counts, slow frames and what caused each
//! repaint), `--measure-startup <file>` (time to the first frame with data), and `PROCWATCH_SHOW`
//! (only the named programs in process lists, for screenshots).
use std::path::PathBuf;

/// Screenshots for the docs: `PROCWATCH_SHOW=brave.exe,explorer.exe,...` shows only those
/// programs in every process list, so a picture holds real data with nothing private in it (no
/// project names, paths or other apps). Off unless the variable is set; never saved anywhere.
pub fn shown_only(
    snap: std::sync::Arc<procwatch_core::model::Snapshot>,
) -> std::sync::Arc<procwatch_core::model::Snapshot> {
    if allow_list().is_none() {
        return snap;
    }
    let mut s = (*snap).clone();
    s.processes.retain(|r| shown(&r.name));
    std::sync::Arc::new(s)
}

/// Whether program `name` may appear (always, unless `PROCWATCH_SHOW` is set). The one rule for
/// every list that names programs: the process lists, Power's energy per app, App history.
pub fn shown(name: &str) -> bool {
    allow_list().is_none_or(|a| a.contains(&name.to_lowercase()))
}

fn allow_list() -> Option<&'static Vec<String>> {
    static ALLOW: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    ALLOW
        .get_or_init(|| {
            std::env::var("PROCWATCH_SHOW")
                .ok()
                .map(|v| v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect())
        })
        .as_ref()
}

#[derive(Default)]
pub struct FrameStats {
    frames: u64,
    slow: u64,
    worst_ms: f64,
    total_ms: f64,
    /// What asked for each frame, counted by source location.
    causes: std::collections::BTreeMap<String, u64>,
}

impl FrameStats {
    /// Counts one frame that took `ms` to build, and why it ran.
    pub fn record(&mut self, ctx: &egui::Context, ms: f64) {
        self.frames += 1;
        self.slow += u64::from(ms > 16.0);
        self.worst_ms = self.worst_ms.max(ms);
        self.total_ms += ms;
        for e in ctx.input(|i| i.events.clone()) {
            let k = format!("{e:?}");
            *self
                .causes
                .entry(format!("event {}", k.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("")))
                .or_default() += 1;
        }
        for c in ctx.repaint_causes() {
            *self.causes.entry(c.to_string()).or_default() += 1;
        }
        // egui's settle frame after an immediate repaint request shows up here.
        if ctx.input(|i| i.events.is_empty()) && ctx.repaint_causes().is_empty() {
            *self.causes.entry("no cause, no input".into()).or_default() += 1;
        }
    }

    pub fn write(&self, path: &PathBuf) {
        let head = format!(
            "frames {} slow(>16ms) {} worst {:.1} ms avg {:.2} ms",
            self.frames,
            self.slow,
            self.worst_ms,
            self.total_ms / self.frames.max(1) as f64
        );
        let causes: String = self.causes.iter().map(|(c, n)| format!("\n{n} {c}")).collect();
        let _ = std::fs::write(path, head + &causes);
    }
}

/// `--measure-startup`: once the first snapshot with processes is on screen, write the times and
/// close. `first_frame_ms` remembers when the very first frame was drawn.
pub fn measure_startup(
    ctx: &egui::Context,
    out: &PathBuf,
    started: std::time::Instant,
    first_frame_ms: &mut Option<f64>,
    have_data: bool,
) {
    let first = *first_frame_ms.get_or_insert(started.elapsed().as_secs_f64() * 1000.0);
    if have_data {
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let _ = std::fs::write(out, format!("first frame {first:.0} ms, with data {ms:.0} ms"));
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
