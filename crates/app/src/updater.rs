//! Updates: a check for a newer release shortly after start and then every 6 hours (while the
//! setting is on). When one is out, a button in the title bar and a line in the tray tip say so;
//! nothing pops up or moves on the page. The button takes it from there: "Update available"
//! downloads the installer and checks it against the release's checksums, then "Restart to update"
//! runs it (it closes procwatch and starts the new version). Nothing downloads or installs until
//! clicked. A copy unpacked from the zip opens the release page instead. The first start after an
//! update offers "What's new" in the same place. Settings → Updates has the same step, the on/off
//! switch and Check now.
use crate::theme::Palette;
use crate::widgets::dialog::button;
use egui::{RichText, Ui};
use procwatch_core::update::{self, Note, Release};
use procwatch_platform::update::Install;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first check waits this long after start, so it never competes with opening the window.
const FIRST_CHECK: Duration = Duration::from_secs(5);
const EVERY: Duration = Duration::from_secs(6 * 3600);
/// Larger answers are refused (the release info is a few KB; the installer a few MB).
const MAX_INFO: u64 = 1 << 20;
const MAX_INSTALLER: u64 = 200 << 20;

#[derive(Clone)]
enum Phase {
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Bytes so far of the installer's size.
    Downloading(Release, Arc<AtomicU64>),
    /// Downloaded and checked; installs when the user says so ("Restart to update").
    Ready(Release, std::path::PathBuf),
    /// The installer is running: it closes procwatch and starts the new one.
    Installing(Release, Instant),
    /// The check failed (shown only in Settings: a background check shouldn't nag).
    Failed(String),
    /// Downloading or starting the installer failed.
    UpdateFailed(Release, String),
}

impl Phase {
    /// The newer release waiting to be installed, if any.
    fn release(&self) -> Option<&Release> {
        match self {
            Phase::Available(r) | Phase::Downloading(r, _) | Phase::Ready(r, _) | Phase::UpdateFailed(r, _) => Some(r),
            _ => None,
        }
    }

    fn busy(&self) -> bool {
        matches!(self, Phase::Checking | Phase::Downloading(..) | Phase::Installing(..))
    }
}

struct State {
    phase: Phase,
    started: Instant,
    last_check: Option<Instant>,
    /// First start after an update, and its notes haven't been opened yet.
    updated: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// The pill was clicked: Settings scrolls to its Updates section once.
static REVEAL: AtomicBool = AtomicBool::new(false);

/// This copy's version. Debug builds can pretend to be older (`PROCWATCH_PRETEND_VERSION=0.1.0`) to
/// see the update pill and Settings against a real release; release builds always use their own.
fn current() -> String {
    #[cfg(debug_assertions)]
    if let Ok(v) = std::env::var("PROCWATCH_PRETEND_VERSION") {
        return v;
    }
    env!("CARGO_PKG_VERSION").to_string()
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap();
    let s = g.get_or_insert_with(|| {
        // An installer downloaded earlier but not run yet stays for the first check to offer again;
        // one that has run (or is older than this copy) goes.
        if !downloads().iter().any(|n| update::is_waiting(n, &current())) {
            let _ = std::fs::remove_dir_all(download_dir());
        }
        State { phase: Phase::Idle, started: Instant::now(), last_check: None, updated: false }
    });
    f(s)
}

/// procwatch started: `seen` is the version last opened, now this one.
pub fn opened(seen: &mut String) {
    let updated = update::just_updated(seen, &current());
    with(|s| s.updated = updated);
    *seen = current();
}

pub fn download_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("procwatch-update")
}

/// Names of the files downloaded for an update.
fn downloads() -> Vec<String> {
    let files = std::fs::read_dir(download_dir()).into_iter().flatten().flatten();
    files.map(|f| f.file_name().to_string_lossy().into_owned()).collect()
}

/// How long "Updating…" waits for the installer to close procwatch before saying it didn't.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(120);

/// Call every frame: starts a check when one is due.
pub fn tick(ctx: &egui::Context, enabled: bool) {
    // The installer should have closed procwatch within seconds (or a minute with an administrator
    // prompt). Still here: it failed, was cancelled, or updated another copy.
    with(|s| {
        if let Phase::Installing(r, at) = &s.phase {
            if at.elapsed() >= INSTALL_TIMEOUT {
                let msg = "The installer didn't restart this copy: it was cancelled, or installed to another folder.";
                s.phase = Phase::UpdateFailed(r.clone(), msg.into());
            } else {
                ctx.request_repaint_after(Duration::from_secs(5));
            }
        }
    });
    if !enabled {
        return;
    }
    let (busy, left) = with(|s| {
        let left = match s.last_check {
            None => FIRST_CHECK.saturating_sub(s.started.elapsed()),
            Some(t) => EVERY.saturating_sub(t.elapsed()),
        };
        (s.phase.busy(), left)
    });
    if !left.is_zero() {
        // Wake for the next check even when nothing else repaints.
        ctx.request_repaint_after(left);
    } else if !busy {
        check(ctx);
    }
}

/// Looks for a newer release now, on a thread.
fn check(ctx: &egui::Context) {
    let known = with(|s| {
        s.last_check = Some(Instant::now());
        std::mem::replace(&mut s.phase, Phase::Checking)
    });
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = procwatch_platform::update::get(update::LATEST_URL, MAX_INFO, &AtomicU64::new(0));
        let phase = match r {
            Ok(body) => match update::parse_latest(&String::from_utf8_lossy(&body)) {
                // Already downloaded (or failed) for this very version: keep that, don't start over.
                Some(rel) if known.release().is_some_and(|k| k.version == rel.version) => known,
                // Downloaded before procwatch was last closed: straight to "Restart to update".
                Some(rel) if update::is_newer(&rel.version, &current()) => match downloaded(&rel) {
                    Some(path) => Phase::Ready(rel, path),
                    None => Phase::Available(rel),
                },
                Some(_) => Phase::UpToDate,
                None => Phase::Failed("The release information couldn't be read.".into()),
            },
            // Offline for a moment: an update already found stays offered.
            Err(_) if known.release().is_some() => known,
            Err(e) => Phase::Failed(format!("Couldn't check for updates: {e}")),
        };
        with(|s| s.phase = phase);
        ctx.request_repaint();
    });
}

/// The next step for the waiting update: download it (a portable copy opens the release page
/// instead), or, once downloaded, run the installer. Nothing while busy.
fn advance(ctx: &egui::Context) {
    let phase = with(|s| s.phase.clone());
    match phase {
        Phase::Available(rel) | Phase::UpdateFailed(rel, _) => {
            if portable() {
                let _ = procwatch_platform::process_control().open_url(&rel.page);
                return;
            }
            let got = Arc::new(AtomicU64::new(0));
            with(|s| s.phase = Phase::Downloading(rel.clone(), got.clone()));
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let phase = match download(&rel, &got) {
                    Ok(path) => Phase::Ready(rel, path),
                    Err(e) => Phase::UpdateFailed(rel, e),
                };
                with(|s| s.phase = phase);
                ctx.request_repaint();
            });
        }
        Phase::Ready(rel, path) => {
            let Install::Installer { all_users } = procwatch_platform::update::install() else { return };
            with(|s| {
                s.phase = match procwatch_platform::update::run_installer(&path, all_users) {
                    Ok(()) => Phase::Installing(rel, Instant::now()),
                    Err(e) => Phase::UpdateFailed(rel, format!("Couldn't start the installer: {e}")),
                }
            });
        }
        _ => {}
    }
}

/// A copy unpacked from the zip, which can't run the installer over itself.
fn portable() -> bool {
    procwatch_platform::update::install() == Install::Portable
}

/// What the title bar shows for updates: its text, tooltip, the progress (0–1) while downloading,
/// and whether a click does something.
pub struct Pill {
    pub text: String,
    pub tip: String,
    pub progress: Option<f32>,
    pub clickable: bool,
}

pub fn pill() -> Option<Pill> {
    let (phase, updated) = with(|s| (s.phase.clone(), s.updated));
    let (text, tip, progress, clickable) = match &phase {
        Phase::Available(r) if portable() => (
            "Update available".into(),
            format!("procwatch {} is out. Click for its download page.", r.version),
            None,
            true,
        ),
        Phase::Available(r) => (
            "Update available".into(),
            format!("procwatch {} is out (you have {}). Click to download.", r.version, current()),
            None,
            true,
        ),
        Phase::Downloading(r, got) => {
            let total = r.installer.as_ref().map_or(0, |a| a.size).max(1);
            let f = (got.load(Ordering::Relaxed) as f32 / total as f32).min(1.0);
            (format!("Downloading… {:.0}%", f * 100.0), format!("Downloading procwatch {}.", r.version), Some(f), false)
        }
        Phase::Ready(r, _) => (
            "Restart to update".into(),
            format!("procwatch {} is downloaded and checked. Click to install and reopen.", r.version),
            None,
            true,
        ),
        Phase::Installing(r, _) => ("Updating…".into(), format!("Installing procwatch {}.", r.version), None, false),
        Phase::UpdateFailed(r, e) => {
            ("Update failed · retry".into(), format!("procwatch {}: {e}\nClick to try again.", r.version), None, true)
        }
        _ if updated => (
            format!("What's new in {}", current()),
            "procwatch was updated. Click to see what changed.".into(),
            None,
            true,
        ),
        _ => return None,
    };
    Some(Pill { text, tip, progress, clickable })
}

/// The title bar's update button was clicked.
pub fn pill_clicked(ctx: &egui::Context) {
    if with(|s| s.updated && s.phase.release().is_none()) {
        whats_new();
    } else {
        advance(ctx);
    }
}

/// Every version's notes, built in: What's new works offline.
const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// The open What's new panel.
struct Notes {
    title: String,
    notes: Vec<Note>,
    page: String,
}

static NOTES: Mutex<Option<Notes>> = Mutex::new(None);

/// Opens What's new: the waiting update's notes (they came with the check) or, when none is
/// waiting, this version's and all earlier ones, for whoever skipped a few.
pub fn whats_new() {
    let open = match with(|s| s.phase.release().cloned()) {
        Some(r) => {
            Notes { title: format!("What's new in {}", r.version), notes: update::notes(&r.notes), page: r.page }
        }
        None => {
            with(|s| s.updated = false);
            Notes {
                title: "What's new".into(),
                notes: update::notes(update::released(CHANGELOG)),
                page: update::release_page(&current()),
            }
        }
    };
    *NOTES.lock().unwrap() = Some(open);
}

/// Draws What's new while it's open. Call every frame.
pub fn show_notes(ctx: &egui::Context, p: Palette) {
    let mut open = NOTES.lock().unwrap();
    let Some(n) = &*open else { return };
    let body = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        for (i, note) in n.notes.iter().enumerate() {
            match note {
                Note::Version(v) => {
                    ui.add_space(if i == 0 { 0.0 } else { 18.0 });
                    ui.label(RichText::new(v).size(15.0).strong().color(p.accent));
                }
                Note::Heading(h) => {
                    ui.add_space(4.0);
                    ui.label(RichText::new(h).strong().color(p.text));
                }
                Note::Bullet(b) => crate::widgets::text::bullet(ui, b, p),
                Note::Text(t) => {
                    ui.label(RichText::new(t).color(p.text));
                }
            }
        }
    };
    let closed = crate::widgets::dialog::panel(ctx, "whats-new", p, &n.title, "", body, |ui| {
        if button(ui, "Open on GitHub", None, p).clicked() {
            let _ = procwatch_platform::process_control().open_url(&n.page);
        }
        false
    });
    if closed {
        *open = None;
    }
}

/// The installer for `rel` if an earlier download of it is still there and whole: checked against
/// the release's checksums again, since anything could have changed the file since.
fn downloaded(rel: &Release) -> Option<std::path::PathBuf> {
    if portable() {
        return None;
    }
    let name = &rel.installer.as_ref()?.name;
    if !downloads().contains(name) {
        // Only an older version's installer, if anything: this release replaces it.
        let _ = std::fs::remove_dir_all(download_dir());
        return None;
    }
    let path = download_dir().join(name);
    let data = std::fs::read(&path).ok()?;
    let want = wanted_checksum(rel).ok()?;
    (procwatch_platform::update::sha256(&data) == Some(want)).then_some(path)
}

/// The checksum the release lists for its installer.
fn wanted_checksum(rel: &Release) -> Result<[u8; 32], String> {
    let (Some(inst), Some(sums)) = (&rel.installer, &rel.checksums) else {
        return Err("This release has no installer. Download it from its page (What's new).".into());
    };
    let sums = procwatch_platform::update::get(&sums.url, MAX_INFO, &AtomicU64::new(0)).map_err(|e| e.to_string())?;
    update::checksum_for(&String::from_utf8_lossy(&sums), &inst.name)
        .ok_or_else(|| "The installer isn't listed in the release's checksums.".into())
}

/// The installer, checked against SHA256SUMS.txt, saved in a temporary folder.
fn download(rel: &Release, got: &AtomicU64) -> Result<std::path::PathBuf, String> {
    let want = wanted_checksum(rel)?;
    let inst = rel.installer.as_ref().ok_or("This release has no installer.")?;
    let data = procwatch_platform::update::get(&inst.url, MAX_INSTALLER, got).map_err(|e| e.to_string())?;
    if procwatch_platform::update::sha256(&data) != Some(want) {
        return Err("The download didn't match its checksum, so it wasn't run. Try again later.".into());
    }
    let dir = download_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(&inst.name);
    std::fs::write(&path, &data).map_err(|e| format!("Couldn't save the installer: {e}"))?;
    Ok(path)
}

/// The version waiting to be installed, for the title bar's pill.
pub fn waiting() -> Option<String> {
    with(|s| s.phase.release().map(|r| r.version.clone()))
}

/// A line for the tray tip while an update is waiting.
pub fn tray_line() -> Option<String> {
    waiting().map(|v| format!("Update available: {v}"))
}

/// "Update settings" from the button's menu: the caller opens Settings, which scrolls to Updates.
pub fn reveal() {
    REVEAL.store(true, Ordering::Relaxed);
}

/// Settings → Updates → Version: this version and whether it's the latest or, when a newer one is
/// out, which, with the next step (the same as the title bar's button) and What's new.
pub fn settings_version(ui: &mut Ui, p: Palette) {
    if REVEAL.swap(false, Ordering::Relaxed) {
        ui.scroll_to_cursor(Some(egui::Align::Center));
    }
    let phase = with(|s| s.phase.clone());
    let have = current();
    let status = match &phase {
        Phase::Idle | Phase::Failed(_) => have,
        Phase::Checking => format!("{have} · checking…"),
        Phase::UpToDate => format!("{have} · up to date"),
        Phase::Available(r) | Phase::UpdateFailed(r, _) => format!("{} is available (you have {have})", r.version),
        Phase::Downloading(r, _) => format!("Downloading {} (you have {have})", r.version),
        Phase::Ready(r, _) => format!("{} is ready to install (you have {have})", r.version),
        Phase::Installing(r, _) => format!("Installing {}…", r.version),
    };
    ui.label(RichText::new(status).color(p.text));
    if let Phase::Failed(e) | Phase::UpdateFailed(_, e) = &phase {
        ui.label(RichText::new(e).size(12.0).color(ui.visuals().warn_fg_color));
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let action = match &phase {
            Phase::Available(_) if portable() => Some("Open download page"),
            Phase::Available(_) => Some("Download"),
            Phase::Ready(..) => Some("Restart to update"),
            Phase::UpdateFailed(..) => Some("Try again"),
            _ => None,
        };
        if let Some(text) = action {
            if button(ui, text, Some(p.accent), p).clicked() {
                advance(ui.ctx());
            }
        } else if let Some(f) = pill().and_then(|pill| pill.progress) {
            ui.add(egui::ProgressBar::new(f).desired_width(200.0).show_percentage());
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if !matches!(phase, Phase::Installing(..)) {
            let checking = phase.busy();
            if ui.add_enabled_ui(!checking, |ui| button(ui, "Check now", None, p)).inner.clicked() {
                check(ui.ctx());
            }
        }
        if button(ui, "What's new", None, p).clicked() {
            whats_new();
        }
    });
}

/// Settings → Updates → Automatic: the on/off switch and what a check does.
pub fn settings_automatic(ui: &mut Ui, on: &mut bool, p: Palette) {
    crate::widgets::access::checkbox(ui, on, "Check for updates");
    crate::widgets::text::hint(
        ui,
        "Asks GitHub at start and every 6 hours; nothing else is sent. You choose when to download and install.",
        p,
    );
}
