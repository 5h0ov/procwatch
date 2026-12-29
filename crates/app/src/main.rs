// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions_ui;
mod app;
mod elevate;
mod format;
mod nav;
mod pages;
mod sidebar;
mod theme;
mod title_bar;
mod updater;
mod widgets;

/// "procwatch", or "procwatch (Administrator)" when running elevated, as Windows' own tools say.
pub fn window_title() -> &'static str {
    if procwatch_platform::caps().elevated {
        "procwatch (Administrator)"
    } else {
        "procwatch"
    }
}

/// Asks a running procwatch to quit and waits (up to 10 s) until it has saved and gone, so its
/// files can be replaced. True if one was running.
fn quit_running() -> bool {
    if !procwatch_platform::quit::request() {
        return false;
    }
    // The signal exists for as long as that procwatch does; asking again while it closes is harmless.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::time::Instant::now() < until && procwatch_platform::quit::request() {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    // A moment more for the process to finish exiting after it dropped the signal.
    std::thread::sleep(std::time::Duration::from_millis(300));
    true
}

/// Undoes what procwatch changed outside its own files: starting with the OS, and the task manager
/// redirect when it points at this copy (that one is system-wide, so it asks for permission). Each
/// step is best-effort: a declined prompt must not stop the uninstall.
fn uninstall() {
    quit_running();
    let caps = procwatch_platform::caps();
    if caps.autostart {
        let _ = procwatch_platform::set_autostart(false, false);
    }
    if caps.taskmgr_redirect {
        let me = std::env::current_exe().ok().map(|e| e.display().to_string()).unwrap_or_default();
        let ours = procwatch_platform::taskmgr::replacement()
            .is_some_and(|c| c.trim().trim_matches('"').eq_ignore_ascii_case(&me));
        if ours {
            let _ = elevate::or_elevate(
                procwatch_platform::taskmgr::set_replace(false),
                procwatch_core::elevated::ElevatedAction::ReplaceTaskManager(false),
            );
        }
    }
}

fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    // `--measure-startup <file>`: write ms until the first frame with data, then quit (for docs/perf.md).
    let args: Vec<String> = std::env::args().collect();
    // `--elevated <action> …`: the elevated helper started for one action that needed administrator
    // rights (see procwatch_core::elevated). Do it, report through the exit code, no window.
    if args.get(1).map(String::as_str) == Some(procwatch_core::elevated::FLAG) {
        std::process::exit(procwatch_platform::perform_elevated(&args[2..]));
    }
    // `--uninstall`: run by the uninstaller before it removes the files, so nothing procwatch set in
    // the system is left pointing at a deleted exe (Ctrl+Shift+Esc would open nothing).
    if args.get(1).map(String::as_str) == Some("--uninstall") {
        uninstall();
        return Ok(());
    }
    // `--quit`: run by the installer before replacing the files. Exit code 0 when a procwatch was
    // running (and has now quit), so the installer knows to start the new one afterwards.
    if args.get(1).map(String::as_str) == Some("--quit") {
        std::process::exit(if quit_running() { 0 } else { 1 });
    }
    // `--install [autostart] [admin]`: run by the installer with the options ticked there. They go
    // through the same settings and calls as the Settings page, so the two always agree.
    if args.get(1).map(String::as_str) == Some("--install") {
        let path = procwatch_core::settings::default_path();
        let mut s = procwatch_core::settings::load(&path);
        let want = |o: &str| args[2..].iter().any(|a| a == o);
        if want("autostart") && procwatch_platform::caps().autostart {
            s.start_with_os = procwatch_platform::set_autostart(true, s.start_minimized).is_ok();
        }
        if want("admin") && procwatch_platform::caps().can_elevate {
            s.always_admin = true;
        }
        let _ = procwatch_core::settings::save(&path, &s);
        return Ok(());
    }
    // `--debug-frames <file>`: on exit, write how many frames took over 16 ms to build.
    let debug_frames =
        args.iter().position(|a| a == "--debug-frames").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    let measure =
        args.iter().position(|a| a == "--measure-startup").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);
    let open = args.iter().position(|a| a == "--open").and_then(|i| args.get(i + 1)).cloned();
    // `--no-focus`: open without taking keyboard focus (used when testing while someone works).
    let no_focus = args.iter().any(|a| a == "--no-focus");
    // `--after <pid>`: started by "Restart as administrator"; let the old copy save its settings first.
    if let Some(pid) =
        args.iter().position(|a| a == "--after").and_then(|i| args.get(i + 1)).and_then(|p| p.parse().ok())
    {
        procwatch_platform::wait_for_exit(pid, std::time::Duration::from_secs(10));
    }
    // One procwatch at a time: a second start (Ctrl+Shift+Esc with the Task Manager redirect, or a
    // double-click while it sits in the tray) shows the open one instead. "Restart as administrator"
    // (--after) is exempt: the old copy is on its way out.
    if !args.iter().any(|a| a == "--after") && procwatch_platform::taskmgr::focus_existing() {
        return Ok(());
    }
    procwatch_platform::taskmgr::own_identity(&args);
    let path = procwatch_core::settings::default_path();
    let settings = procwatch_core::settings::load(&path);
    // "Always start as administrator": ask once at launch. Declining just starts normally.
    if settings.always_admin && !procwatch_platform::caps().elevated && !args.iter().any(|a| a == "--after") {
        let rest: Vec<&str> = args.iter().skip(1).map(String::as_str).collect();
        if procwatch_platform::relaunch_elevated(&rest).is_ok() {
            return Ok(());
        }
    }
    // Starts hidden; the first frame fits the window to the monitor (see App::fit_window) and shows it,
    // so it never flashes at the wrong size.
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(window_title())
        .with_inner_size(settings.window_size.unwrap_or([1280.0, 800.0]))
        .with_min_inner_size([760.0, 480.0])
        .with_maximized(settings.window_maximized)
        .with_visible(false)
        // No icon from eframe (it would replace ours with its default): the window uses the
        // exe's own icon (see build.rs and use_app_icon).
        .with_icon(std::sync::Arc::new(egui::IconData::default()))
        // Transparent so the blur or the transparency setting can show through; with
        // the backdrop off the panels are fully opaque, so it looks the same as a normal window.
        .with_transparent(true)
        // Where it can, procwatch draws its own title bar (see title_bar.rs).
        .with_decorations(!procwatch_platform::caps().custom_title_bar)
        .with_active(!no_focus);
    if let Some(pos) = settings.window_pos {
        viewport = viewport.with_position(pos);
    }
    let options = eframe::NativeOptions { viewport, centered: settings.window_pos.is_none(), ..Default::default() };
    eframe::run_native(
        "procwatch",
        options,
        Box::new(move |cc| {
            Ok(Box::new(app::App::new(
                cc,
                settings,
                path,
                app::Launch {
                    started,
                    measure,
                    debug_frames,
                    open,
                    minimized: args.iter().any(|a| a == "--minimized"),
                },
            )))
        }),
    )
}
