//! The process list's richer tooltips: a process's name, program and arguments, and what the
//! Power column does and doesn't count.
use crate::theme::Palette;
use egui::Ui;

/// What the Power column is and isn't (the collector adds each process's GPU share to its CPU share).
pub(super) fn power_tip(ui: &mut Ui, p: Palette) {
    crate::widgets::tip::Rich::new(ui, p)
        .title("Power (Est.)")
        .sub("Watts each app uses right now")
        .callout("An estimate: the system doesn't measure power per app")
        .bullet("CPU: the processor's power sensor, split by each app's share of CPU cycles")
        .bullet("GPU: the graphics card's power, split by each app's share of GPU time, when the GPU reports it")
        .bullet("Screen, disk, network and the rest of the PC aren't counted")
        .sub("Click to sort · right-click for columns");
}

/// The Network header: what it counts, and every process's upload and download right now.
pub(super) fn network_tip(ui: &mut Ui, snap: &procwatch_core::model::Snapshot, p: Palette) {
    let sum = |f: fn(&procwatch_core::model::ProcessRow) -> Option<f64>| {
        crate::format::bits(snap.processes.iter().filter_map(f).reduce(|a, b| a + b))
    };
    crate::widgets::tip::Rich::new(ui, p)
        .title("Network")
        .sub("Data each app sends and receives")
        .heading("All apps now")
        .bullet(&format!("Upload: {}", sum(|r| r.net_send_bps)))
        .bullet(&format!("Download: {}", sum(|r| r.net_recv_bps)))
        .heading("Counted")
        .bullet("TCP and UDP data, from the system's own network events (administrator only)")
        .sub("Click to sort · right-click for columns");
}

/// A Network cell: its upload and download apart.
pub(super) fn network_split_tip(ui: &mut Ui, send: Option<f64>, recv: Option<f64>, p: Palette) {
    crate::widgets::tip::Rich::new(ui, p)
        .title("Network")
        .bullet(&format!("Upload: {}", crate::format::bits(send)))
        .bullet(&format!("Download: {}", crate::format::bits(recv)));
}

/// Hovering a process name: a quick look. Tooltips can't scroll (egui hides them while scrolling),
/// so a long command line is cut short and points to the Details panel, which shows it all.
pub(super) fn process_tip(ui: &mut Ui, r: &procwatch_core::model::ProcessRow, p: Palette) {
    let mut t = crate::widgets::tip::Rich::new(ui, p).title(&r.name).sub(&format!("PID {}", r.pid));
    // Paths and arguments are long; give them more room than a sentence-style tooltip.
    t.ui().set_max_width(600.0);
    details(t, r, Some(12));
}

/// Everything about a process, for the Details panel (it scrolls, so nothing is cut).
pub fn process_details(ui: &mut Ui, r: &procwatch_core::model::ProcessRow, p: Palette) {
    // The panel's own width, so long arguments wrap inside it instead of widening it.
    let width = ui.available_width();
    let mut t = crate::widgets::tip::Rich::new(ui, p);
    t.ui().set_max_width(width);
    details(t.sub(&format!("PID {}", r.pid)), r, None);
}

/// The label, program and arguments one per line (a switch keeps its value beside it), so a long
/// command line reads as a list, not a wall. `max_args` cuts the list short (tooltips).
fn details(mut t: crate::widgets::tip::Rich, r: &procwatch_core::model::ProcessRow, max_args: Option<usize>) {
    if let Some(role) = &r.role {
        t = t.callout(role);
    }
    let args = r.cmdline.as_deref().map(procwatch_core::roles::split).unwrap_or_default();
    let program = r.exe_path.as_ref().map(|e| e.display().to_string()).or_else(|| args.first().cloned());
    if let Some(prog) = program {
        t = t.heading("Program").mono(&prog);
    }
    // Pair "--port 3000" on one line; "--lang=en" already is one.
    let mut lines: Vec<String> = Vec::new();
    for a in args.iter().skip(1) {
        match lines.last_mut() {
            Some(last) if last.starts_with('-') && !last.contains([' ', '=']) && !a.starts_with('-') => {
                last.push(' ');
                last.push_str(a);
            }
            _ => lines.push(a.clone()),
        }
    }
    if !lines.is_empty() {
        t = t.heading("Arguments");
        let shown = max_args.unwrap_or(usize::MAX);
        for l in lines.iter().take(shown) {
            t = t.mono(l);
        }
        if lines.len() > shown {
            t.sub(&format!("+{} more · right-click → Details for everything", lines.len() - shown));
        }
    } else if r.cmdline.is_none() {
        t.heading("Command line not available (a protected or system process)");
    }
}
