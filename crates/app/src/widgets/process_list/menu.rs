//! The process list's right-click menu: Task Manager's process actions, as `ProcessAction`s.
use crate::widgets::access::{add, add_enabled, button, checkbox, menu_button};
use egui::Ui;
use procwatch_core::actions::{CopyWhat, Priority, ProcessAction};
use procwatch_core::model::Pid;
use procwatch_core::tree::TreeNode;

fn descendants(n: &TreeNode, out: &mut Vec<(Pid, Option<u64>)>) {
    for c in &n.children {
        descendants(c, out);
        out.push((c.row.pid, c.row.start_time));
    }
}

/// Task Manager's process menu, offering only what this system and this process support. A row
/// with children also gets Expand all (while part of its branch is closed) and Collapse all (while
/// part is open), set in `expand`.
pub(super) fn context_menu(
    ui: &mut Ui,
    n: &TreeNode,
    expanded: &std::collections::HashSet<Pid>,
    expand: &mut Option<(Vec<Pid>, bool)>,
) -> Option<ProcessAction> {
    let pid = n.row.pid;
    let start = n.row.start_time;
    let control = procwatch_platform::process_control();
    let caps = control.capabilities();
    let mut a = None;
    if !n.children.is_empty() {
        let branch = super::branches(n);
        let some_closed = branch.iter().any(|p| !expanded.contains(p));
        let some_open = branch.iter().any(|p| expanded.contains(p));
        if some_closed && add(ui, egui::Button::new("Expand all").shortcut_text("Shift+→"), "Expand all").clicked() {
            *expand = Some((branch.clone(), true));
        }
        if some_open && add(ui, egui::Button::new("Collapse all").shortcut_text("Shift+←"), "Collapse all").clicked()
        {
            *expand = Some((branch, false));
        }
        ui.separator();
    }
    if caps.switch_to && control.has_window(pid) && button(ui, "Switch to").clicked() {
        a = Some(ProcessAction::SwitchTo(pid));
    }
    if add(ui, egui::Button::new("End task").shortcut_text("Delete"), "End task").clicked() {
        a = Some(ProcessAction::EndTask(pid, start));
    }
    // Only for the desktop shell (the platform decides which): right under End task, as in Task Manager.
    if control.restartable(&n.row.name, n.row.exe_path.as_deref()) && button(ui, "Restart").clicked() {
        a = Some(ProcessAction::Restart(pid, start));
    }
    if !n.children.is_empty() && button(ui, "End process tree").clicked() {
        let mut d = Vec::new();
        descendants(n, &mut d);
        a = Some(ProcessAction::EndTree(pid, start, d));
    }
    ui.separator();
    if caps.efficiency_mode {
        // Unknown state (no access): offer turning it on, like Task Manager.
        let on = control.efficiency_mode(pid).unwrap_or(false);
        let mut checked = on;
        if checkbox(ui, &mut checked, "Efficiency mode").clicked() {
            a = Some(ProcessAction::SetEfficiency(pid, start, !on));
        }
    }
    if caps.priority {
        let current = n.row.base_priority.and_then(Priority::from_base);
        menu_button(ui, "Set priority", |ui| {
            for p in Priority::ALL {
                if add(ui, egui::RadioButton::new(current == Some(p), p.label()), p.label()).clicked() {
                    a = Some(ProcessAction::SetPriority(pid, start, p));
                }
            }
        });
    }
    ui.separator();
    if caps.dump && button(ui, "Create dump file").clicked() {
        a = Some(ProcessAction::CreateDump(pid, start));
    }
    let has_path = n.row.exe_path.is_some();
    if add_enabled(ui, has_path, egui::Button::new("Open file location"), "Open file location").clicked() {
        a = Some(ProcessAction::OpenFileLocation(pid));
    }
    if button(ui, "Search online").clicked() {
        a = Some(ProcessAction::SearchOnline(pid));
    }
    if button(ui, "Details").clicked() {
        a = Some(ProcessAction::Details(pid));
    }
    if caps.properties && add_enabled(ui, has_path, egui::Button::new("Properties"), "Properties").clicked() {
        a = Some(ProcessAction::Properties(pid));
    }
    // Copying goes through an action: the path and command line are read only when asked for.
    let what = [CopyWhat::Name, CopyWhat::Pid, CopyWhat::Path, CopyWhat::CommandLine];
    if let Some(i) = crate::widgets::menu::pick_copy(ui, &["Name", "PID", "Path", "Command line"]) {
        a = Some(ProcessAction::Copy(what[i], pid));
    }
    a
}
