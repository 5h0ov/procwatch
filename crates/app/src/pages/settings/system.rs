//! Settings that reach into the OS: startup and tray, the Task Manager redirect, ending tasks,
//! administrator permissions, and the About group.
use super::layout::{grid, name, row, section};
use crate::theme::Palette;
use crate::widgets::text::hint;
use egui::{RichText, Ui};
use procwatch_core::settings::Settings;

/// Startup and tray, Task Manager, Ending tasks and Permissions, each only where the system has it.
pub(super) fn show(ui: &mut Ui, s: &mut Settings, p: Palette) {
    let caps = procwatch_platform::caps();
    if caps.autostart || caps.tray {
        section(ui, "Startup and tray", p);
        grid(ui, "startup", |ui| {
            if caps.autostart {
                row(ui, "Sign-in", p, |ui| {
                    let sign_in = format!("Start procwatch when I sign in to {}", caps.os_name);
                    crate::widgets::access::checkbox(ui, &mut s.start_with_os, &sign_in);
                    let minimised = egui::Checkbox::new(&mut s.start_minimized, "Start minimised");
                    crate::widgets::access::add_enabled(ui, s.start_with_os, minimised, "Start minimised");
                    if caps.startup_apps {
                        hint(ui, "It is listed in Startup apps as \"procwatch\".", p);
                    }
                });
            }
            if caps.tray {
                row(ui, "Closing the window", p, |ui| {
                    crate::widgets::access::checkbox(ui, &mut s.close_to_tray, "Keep procwatch running in the tray");
                    hint(ui, "It keeps collecting app history and energy. Hover its tray icon for a summary; open or exit it from there.", p);
                });
            }
        });
    }

    if caps.taskmgr_redirect {
        section(ui, "Task Manager", p);
        grid(ui, "taskmgr", |ui| row(ui, "Replace Task Manager", p, |ui| task_manager(ui, p)));
    }

    section(ui, "Updates", p);
    grid(ui, "updates", |ui| {
        row(ui, "New versions", p, |ui| crate::updater::settings_row(ui, &mut s.check_updates, p))
    });

    section(ui, "Ending tasks", p);
    grid(ui, "endtask", |ui| {
        row(ui, "Confirm", p, |ui| {
            crate::widgets::access::checkbox(ui, &mut s.confirm_end_task, "Ask before ending a task");
            hint(ui, "The system's own core processes always ask: ending one can crash the PC.", p);
        });
    });

    if caps.can_elevate {
        section(ui, "Permissions", p);
        grid(ui, "admin", |ui| {
            row(ui, "Administrator", p, |ui| {
                if caps.elevated {
                    ui.label(RichText::new("Running as administrator").color(p.text));
                } else {
                    restart_as_admin_button(ui, "settings");
                }
                crate::widgets::access::checkbox(ui, &mut s.always_admin, "Always start as administrator");
                hint(
                    ui,
                    "Without it, procwatch asks for permission only when an action needs it (like stopping a service).",
                    p,
                );
            });
        });
    }
}

pub(super) fn about(ui: &mut Ui, p: Palette) {
    section(ui, "About", p);
    grid(ui, "about", |ui| {
        name(ui, "Version", p);
        ui.label(RichText::new(env!("CARGO_PKG_VERSION")).color(p.text));
        ui.end_row();
        name(ui, "Licence", p);
        ui.label(RichText::new("MIT or Apache-2.0").color(p.text));
        ui.end_row();
        name(ui, "Data folder", p);
        let dir = procwatch_core::settings::default_path().parent().map(|d| d.to_path_buf());
        ui.horizontal(|ui| {
            if let Some(d) = &dir {
                ui.label(RichText::new(d.display().to_string()).color(p.muted));
                let open = ui.small_button("Open");
                crate::widgets::access::click(ui, &open, "Open folder");
                if open.clicked() {
                    let _ = procwatch_platform::process_control().reveal(d);
                }
            }
        });
        ui.end_row();
    });
}

/// The last failure turning the Task Manager redirect on or off, shown under the option.
static TASKMGR_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// "Open procwatch instead of Task Manager". The OS's setting is the truth (another copy or another
/// tool may have changed it), so it's read each time this draws rather than kept in settings.
fn task_manager(ui: &mut Ui, p: Palette) {
    use procwatch_platform::taskmgr;
    let current = taskmgr::replacement().map(|c| c.trim().trim_matches('"').to_string());
    let me = std::env::current_exe().ok().map(|e| e.display().to_string()).unwrap_or_default();
    let ours = current.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(&me));
    let set = |on: bool, ctx: egui::Context| {
        // On a thread: the permission prompt would otherwise freeze the window while it's open.
        std::thread::spawn(move || {
            let r = crate::elevate::or_elevate(
                taskmgr::set_replace(on),
                procwatch_core::elevated::ElevatedAction::ReplaceTaskManager(on),
            );
            *TASKMGR_ERROR.lock().unwrap() = r.err().map(|e| e.to_string());
            ctx.request_repaint();
        });
    };
    let mut on = ours;
    if crate::widgets::access::checkbox(ui, &mut on, "Open procwatch instead of Task Manager").changed() {
        set(on, ui.ctx().clone());
    }
    match current.as_deref() {
        Some(c) if !ours && c.to_ascii_lowercase().ends_with("procwatch.exe") => {
            hint(ui, format!("Set to procwatch in another folder: {c}"), p);
            if crate::widgets::access::button(ui, "Use this copy").clicked() {
                set(true, ui.ctx().clone());
            }
        }
        Some(c) if !ours => {
            hint(ui, format!("Another app opens instead of Task Manager now: {c}. Turning this on replaces it."), p)
        }
        _ => {}
    }
    hint(ui, "Ctrl+Shift+Esc, Ctrl+Alt+Del and the taskbar's Task Manager open procwatch. Asks for administrator permission to change.", p);
    if ours && crate::widgets::access::button(ui, "Open Windows Task Manager").clicked() {
        // It has to start elevated: started by a normal procwatch, Task Manager runs without rights,
        // restarts itself as administrator, and that relaunch goes through the redirect back to
        // procwatch. So a normal procwatch goes straight to the permission prompt (an elevated
        // helper starts it); on a thread, so the window doesn't freeze while the prompt is up.
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            let first = if procwatch_platform::caps().elevated {
                taskmgr::open_real()
            } else {
                Err(procwatch_core::actions::ActionError::AccessDenied)
            };
            let r = crate::elevate::or_elevate(first, procwatch_core::elevated::ElevatedAction::OpenTaskManager);
            // Declining the prompt is the user's choice, not an error.
            match r {
                Ok(()) | Err(procwatch_core::actions::ActionError::Cancelled) => {}
                Err(e) => *TASKMGR_ERROR.lock().unwrap() = Some(e.to_string()),
            }
            ctx.request_repaint();
        });
    }
    if let Some(e) = TASKMGR_ERROR.lock().unwrap().as_deref() {
        ui.label(RichText::new(e).size(12.0).color(ui.visuals().warn_fg_color));
    }
}

/// Starts an elevated procwatch on `page` (after the OS's permission prompt) and closes this one.
/// Declining the prompt leaves everything as it was.
pub fn restart_as_admin_button(ui: &mut Ui, page: &str) {
    if crate::widgets::access::button(ui, "Restart as administrator").clicked() {
        let pid = std::process::id().to_string();
        if procwatch_platform::relaunch_elevated(&["--after", &pid, "--open", page]).is_ok() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}
