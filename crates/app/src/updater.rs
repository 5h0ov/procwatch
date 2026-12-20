//! Updates: a check for a newer release shortly after start and then every 6 hours (while the
//! setting is on). When one is out, a button in the title bar and a line in the tray tip say so;
//! nothing pops up or moves on the page. The button takes it from there: "Update available"
//! downloads the installer and checks it against the release's checksums, then "Restart to update"
//! runs it (it closes procwatch and starts the new version). Nothing downloads or installs until
//! clicked. A copy unpacked from the zip opens the release page instead. Settings → Updates has the
//! same button, the on/off switch and Check now.
use crate::theme::Palette;
use egui::{RichText, Ui};
use procwatch_core::update::{self, Release};
use procwatch_platform::update::Install;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The first check waits this long after start, so it never competes with opening the window.
const FIRST_CHECK: Duration = Duration::from_secs(10);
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
        // A new start: any installer downloaded before has run (or been given up on). Don't leave
        // it in Temp.
        let _ = std::fs::remove_dir_all(download_dir());
        State { phase: Phase::Idle, started: Instant::now(), last_check: None }
    });
    f(s)
}

fn download_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("procwatch-update")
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
                let msg = "The installer finished without restarting this copy of procwatch (it may have been cancelled, or installed to a different folder).";
                s.phase = Phase::UpdateFailed(r.clone(), msg.into());
            } else {
                ctx.request_repaint_after(Duration::from_secs(5));
            }
        }
    });
    let due = with(|s| {
        let due = match s.last_check {
            None => s.started.elapsed() >= FIRST_CHECK,
            Some(t) => t.elapsed() >= EVERY,
        };
        enabled && !s.phase.busy() && due
    });
    if due {
        check(ctx);
    } else if enabled {
        // Wake for the next check even when nothing else repaints.
        ctx.request_repaint_after(FIRST_CHECK);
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
                Some(rel) if update::is_newer(&rel.version, &current()) => Phase::Available(rel),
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
            if procwatch_platform::update::install() == Install::Portable {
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

/// What the title bar shows for updates: its text, tooltip, the progress (0–1) while downloading,
/// and whether a click does something.
pub struct Pill {
    pub text: String,
    pub tip: String,
    pub progress: Option<f32>,
    pub clickable: bool,
}

pub fn pill() -> Option<Pill> {
    let phase = with(|s| s.phase.clone());
    let portable = || procwatch_platform::update::install() == Install::Portable;
    let (text, tip, progress, clickable) = match &phase {
        Phase::Available(r) if portable() => (
            "Update available".into(),
            format!("procwatch {} is available. Click to open its download page.", r.version),
            None,
            true,
        ),
        Phase::Available(r) => (
            "Update available".into(),
            format!("procwatch {} is available (you have {}). Click to download it.", r.version, current()),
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
            format!(
                "procwatch {} is downloaded and checked. Click to install it: procwatch closes and opens again.",
                r.version
            ),
            None,
            true,
        ),
        Phase::Installing(r, _) => ("Updating…".into(), format!("Installing procwatch {}.", r.version), None, false),
        Phase::UpdateFailed(r, e) => {
            ("Update failed · retry".into(), format!("procwatch {}: {e}\nClick to try again.", r.version), None, true)
        }
        _ => return None,
    };
    Some(Pill { text, tip, progress, clickable })
}

/// The title bar's update button was clicked.
pub fn pill_clicked(ctx: &egui::Context) {
    advance(ctx);
}

/// "What's new" for the waiting update: its release page.
pub fn whats_new() {
    if let Some(r) = with(|s| s.phase.release().cloned()) {
        let _ = procwatch_platform::process_control().open_url(&r.page);
    }
}

/// The installer, checked against SHA256SUMS.txt, saved in a temporary folder.
fn download(rel: &Release, got: &AtomicU64) -> Result<std::path::PathBuf, String> {
    let (Some(inst), Some(sums)) = (&rel.installer, &rel.checksums) else {
        return Err("This release has no installer to update with; download it from the release page.".into());
    };
    let get =
        |url: &str, max: u64, n: &AtomicU64| procwatch_platform::update::get(url, max, n).map_err(|e| e.to_string());
    let sums = String::from_utf8_lossy(&get(&sums.url, MAX_INFO, &AtomicU64::new(0))?).into_owned();
    let want =
        update::checksum_for(&sums, &inst.name).ok_or("The installer isn't listed in the release's checksums.")?;
    let data = get(&inst.url, MAX_INSTALLER, got)?;
    if procwatch_platform::update::sha256(&data) != Some(want) {
        return Err("The downloaded installer didn't match its checksum, so it wasn't run. Try again later.".into());
    }
    let dir = download_dir();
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

/// Settings → System → Updates: the switch, Check now, and (when one is out) the new version with
/// Update and What's new, the download's progress, or why it failed.
pub fn settings_row(ui: &mut Ui, on: &mut bool, p: Palette) {
    if REVEAL.swap(false, Ordering::Relaxed) {
        ui.scroll_to_cursor(Some(egui::Align::Center));
    }
    let phase = with(|s| s.phase.clone());
    let current = current();
    // The same step as the title bar's button, with the explanation written out.
    if let Some(pill) = pill() {
        ui.label(RichText::new(&pill.tip).color(p.text));
        ui.horizontal(|ui| {
            let b = egui::Button::new(&pill.text);
            if crate::widgets::access::add_enabled(ui, pill.clickable, b, &pill.text).clicked() {
                advance(ui.ctx());
            }
            if let Some(f) = pill.progress {
                ui.add(egui::ProgressBar::new(f).desired_width(160.0));
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            if crate::widgets::access::button(ui, "What's new").clicked() {
                whats_new();
            }
        });
    }
    crate::widgets::access::checkbox(ui, on, "Check for updates automatically");
    ui.horizontal(|ui| {
        if crate::widgets::access::add_enabled(ui, !phase.busy(), egui::Button::new("Check now"), "Check now").clicked()
        {
            check(ui.ctx());
        }
        let status = match &phase {
            Phase::Checking => "Checking…".into(),
            Phase::UpToDate => format!("procwatch {current} is the latest version."),
            Phase::Failed(e) => e.clone(),
            _ => String::new(),
        };
        if !status.is_empty() {
            let color = if matches!(phase, Phase::Failed(_)) { ui.visuals().warn_fg_color } else { p.muted };
            ui.label(RichText::new(status).size(12.0).color(color));
        }
    });
    crate::widgets::text::hint(
        ui,
        "Asks GitHub, where procwatch is published, for the latest version when procwatch starts and every 6 hours; nothing else is sent. Nothing downloads or installs until you click.",
        p,
    );
}
