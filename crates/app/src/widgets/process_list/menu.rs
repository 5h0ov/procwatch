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

/// `a` was chosen for one row (from its menu or a key). When that row is part of a selection of
/// several, the same action for every selected row on screen, each with its own start time (and,
/// for a tree, its own descendants); actions that open one thing (Details, Properties) stay with
/// the row they were chosen on. Otherwise just `a`.
pub(super) fn for_selection(
    a: ProcessAction,
    rows: &[procwatch_core::view::VisibleRow],
    sel: &crate::widgets::select::Selection<super::ProcId>,
) -> Vec<ProcessAction> {
    use ProcessAction::*;
    let chosen = match &a {
        EndTask(p, _) | EndTree(p, _, _) | SetPriority(p, _, _) | SetEfficiency(p, _, _) | Copy(_, p) => *p,
        _ => return vec![a],
    };
    let selected = |n: &TreeNode| sel.contains(&super::proc_id(&n.row));
    if sel.len() < 2 || !rows.iter().any(|r| r.node.row.pid == chosen && selected(r.node)) {
        return vec![a];
    }
    rows.iter()
        .map(|r| r.node)
        .filter(|n| selected(n))
        .map(|n| {
            let (pid, start) = (n.row.pid, n.row.start_time);
            match &a {
                EndTask(..) => EndTask(pid, start),
                EndTree(..) => {
                    let mut d = Vec::new();
                    descendants(n, &mut d);
                    EndTree(pid, start, d)
                }
                SetPriority(_, _, p) => SetPriority(pid, start, *p),
                SetEfficiency(_, _, on) => SetEfficiency(pid, start, *on),
                Copy(w, _) => Copy(*w, pid),
                other => other.clone(),
            }
        })
        .collect()
}

/// Task Manager's process menu, offering only what this system and this process support. A row
/// with children also gets Expand all (while part of its branch is closed) and Collapse all (while
/// part is open), set in `expand`.
/// `many`: how many processes the menu acts on (the right-clicked one is in a selection of that
/// many). With several, only what works on all of them is offered (see `for_selection`).
pub(super) fn context_menu(
    ui: &mut Ui,
    n: &TreeNode,
    many: usize,
    expanded: &std::collections::HashSet<Pid>,
    expand: &mut Option<(Vec<Pid>, bool)>,
) -> Option<ProcessAction> {
    let pid = n.row.pid;
    let start = n.row.start_time;
    let control = procwatch_platform::process_control();
    let caps = control.capabilities();
    let mut a = None;
    if many > 1 {
        ui.label(egui::RichText::new(format!("{many} processes selected")).weak());
        ui.separator();
        if add(ui, egui::Button::new("End tasks").shortcut_text("Delete"), "End tasks").clicked() {
            a = Some(ProcessAction::EndTask(pid, start));
        }
        if button(ui, "End process trees").clicked() {
            a = Some(ProcessAction::EndTree(pid, start, Vec::new()));
        }
        ui.separator();
        if caps.efficiency_mode {
            menu_button(ui, "Efficiency mode", |ui| {
                if button(ui, "On").clicked() {
                    a = Some(ProcessAction::SetEfficiency(pid, start, true));
                }
                if button(ui, "Off").clicked() {
                    a = Some(ProcessAction::SetEfficiency(pid, start, false));
                }
            });
        }
        if caps.priority {
            menu_button(ui, "Set priority", |ui| {
                for p in Priority::ALL {
                    if button(ui, p.label()).clicked() {
                        a = Some(ProcessAction::SetPriority(pid, start, p));
                    }
                }
            });
        }
        ui.separator();
        let what = [CopyWhat::Name, CopyWhat::Pid, CopyWhat::Path, CopyWhat::CommandLine];
        if let Some(i) = crate::widgets::menu::pick_copy(ui, &["Names", "PIDs", "Paths", "Command lines"]) {
            a = Some(ProcessAction::Copy(what[i], pid));
        }
        return a;
    }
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
