//! Drawing one cell of the process list: the name (arrow, icon, count, role) and every value
//! column, with numbers tinted by how heavy they are.
use super::cache::Cache;
use super::tooltip::process_tip;
use super::ROW_H;
use crate::format;
use crate::theme::Palette;
use egui::{Align, Color32, Layout, RichText, Sense, Ui};
use procwatch_core::model::{Pid, ProcessRow, Status};
use procwatch_core::settings::{Column, Settings};
use procwatch_core::tree::TreeNode;
use procwatch_core::view::VisibleRow;

/// Strongest background tint for the heaviest value in a column (fraction of the accent colour).
const MAX_TINT: f32 = 0.16;

#[allow(clippy::too_many_arguments)]
pub(super) fn cell(
    ui: &mut Ui,
    c: Column,
    r: &VisibleRow,
    cache: &Cache,
    s: &Settings,
    p: Palette,
    toggle: &mut Option<Pid>,
) {
    let n = r.node;
    // A row with processes under it always shows the whole group (open or closed), as Task
    // Manager does; each process below shows its own share.
    let use_totals = r.has_children;
    let mem = if use_totals { n.totals.private_bytes } else { n.row.private_bytes };
    let cpu = if use_totals { n.totals.cpu_percent } else { n.row.cpu_percent };
    let pow = if use_totals { n.totals.power_watts } else { n.row.power_watts };
    let disk = if use_totals { n.totals.disk_bps } else { n.row.disk_bps };
    let gpu = if use_totals { n.totals.gpu_percent } else { n.row.gpu_percent };
    let gpu_mem = if use_totals { n.totals.gpu_dedicated } else { n.row.gpu_dedicated };
    let bytes = |v: Option<u64>| format::bytes(v, s.units.binary_names);
    match c {
        Column::Name => name(ui, r, cache, p, toggle, use_totals),
        Column::Pid => num(ui, n.row.pid.to_string(), 0.0, p),
        Column::Memory => num(ui, bytes(mem), tint(mem.map(|v| v as f64), cache.max[0]), p),
        Column::Cpu => num(ui, format::percent(cpu), tint(cpu.map(f64::from), cache.max[1].max(10.0)), p),
        Column::Power => num(ui, format::watts(pow), tint(pow.map(f64::from), cache.max[2].max(2.0)), p),
        Column::Disk => num(ui, format::rate(disk), tint(disk, cache.max[3].max(1e6)), p),
        Column::Commit => num(ui, bytes(n.row.commit_bytes), 0.0, p),
        Column::Threads => num(ui, n.row.threads.map_or(format::DASH.into(), |v| v.to_string()), 0.0, p),
        Column::Handles => num(ui, n.row.handles.map_or(format::DASH.into(), |v| format::thousands(v as u64)), 0.0, p),
        Column::CommandLine => text(ui, n.row.cmdline.as_deref(), p),
        Column::Status => text(ui, Some(if n.row.status == Status::Suspended { "Suspended" } else { "Running" }), p),
        Column::User => text(ui, n.row.details.user.as_deref(), p),
        Column::Description => text(ui, n.row.details.description.as_deref(), p),
        Column::CpuTime => num(ui, format::cpu_time(n.row.cpu_time_100ns), 0.0, p),
        Column::WorkingSet => num(ui, bytes(n.row.working_set), 0.0, p),
        Column::PeakWorkingSet => num(ui, bytes(n.row.peak_working_set), 0.0, p),
        Column::PagedPool => num(ui, bytes(n.row.paged_pool), 0.0, p),
        Column::NonPagedPool => num(ui, bytes(n.row.nonpaged_pool), 0.0, p),
        Column::PageFaults => num(ui, format::count(n.row.page_faults), 0.0, p),
        Column::DiskRead => {
            num(ui, format::rate(if use_totals { n.totals.disk_read_bps } else { n.row.disk_read_bps }), 0.0, p)
        }
        Column::DiskWrite => {
            num(ui, format::rate(if use_totals { n.totals.disk_write_bps } else { n.row.disk_write_bps }), 0.0, p)
        }
        Column::IoReads => num(ui, format::count(n.row.read_ops), 0.0, p),
        Column::IoWrites => num(ui, format::count(n.row.write_ops), 0.0, p),
        Column::BasePriority => text(ui, n.row.base_priority.map(priority_name), p),
        Column::Session => num(ui, n.row.session_id.map_or(format::DASH.into(), |v| v.to_string()), 0.0, p),
        Column::Architecture => text(ui, n.row.details.arch, p),
        Column::Elevated => text(ui, Some(&format::flag(n.row.details.elevated)), p),
        Column::StartTime => {
            text(ui, Some(&format::ago(n.row.start_time.and_then(procwatch_core::rates::process_age))), p)
        }
        Column::ImagePath => text(ui, n.row.exe_path.as_deref().and_then(|p| p.to_str()), p),
        // Blank while the process isn't using a GPU, as in Task Manager.
        Column::GpuEngine => text(ui, n.row.gpu_engine.as_deref().filter(|_| gpu.unwrap_or(0.0) > 0.0), p),
        Column::Gpu => {
            // Which GPU, in small grey before the %, only while it's in use ("GPU 1  6.3%"); the
            // engine is in the tooltip. A collapsed app shows its busiest process's GPU.
            let engine = if use_totals { busiest_engine(n) } else { n.row.gpu_engine.as_deref() };
            let engine = engine.filter(|_| gpu.unwrap_or(0.0) >= 0.05);
            let tag = engine.and_then(|e| e.split(" - ").next());
            let resp = num_tagged(ui, format::percent(gpu), tag, tint(gpu.map(f64::from), 50.0), p);
            if let Some(e) = engine {
                resp.on_hover_text(e);
            }
        }
        Column::GpuMemory => num(ui, bytes(gpu_mem), 0.0, p),
        Column::Network => {
            let t = if use_totals {
                (n.totals.net_bps, n.totals.net_send_bps, n.totals.net_recv_bps)
            } else {
                (n.row.net_bps, n.row.net_send_bps, n.row.net_recv_bps)
            };
            // Tinted against 1 Mbps at least, so a trickle doesn't look heavy on a quiet PC.
            let resp = num_tagged(ui, format::bits(t.0), None, tint(t.0, cache.max[4].max(125_000.0)), p);
            if t.0.is_some() {
                crate::widgets::tip::tip_ui(resp, |ui| super::tooltip::network_split_tip(ui, t.1, t.2, p));
            }
        }
    }
}

/// The Name cell: indent, open/close arrow, program icon, name, "(count)" when collapsed, role.
#[allow(clippy::too_many_arguments)]
fn name(ui: &mut Ui, r: &VisibleRow, cache: &Cache, p: Palette, toggle: &mut Option<Pid>, use_totals: bool) {
    let n = r.node;
    // Arrow, name, count and role sit close together, not a column gap apart.
    crate::widgets::columns::cell_gap(ui);
    ui.add_space(r.depth as f32 * 16.0);
    if r.has_children {
        // Clickable but not a Tab stop: the list is one stop, and ←/→ open and close from the keyboard.
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(12.0, ROW_H), Sense::CLICK);
        chevron(ui, rect, r.expanded, if resp.hovered() { p.text } else { p.muted });
        if resp.clicked() {
            *toggle = Some(n.row.pid);
        }
    } else {
        ui.add_space(12.0);
    }
    // While searching, rows shown only because a match is inside them are dimmed.
    let context_only = !cache.matched.is_empty() && !cache.matched.contains(&n.row.pid);
    let count = count_desc(n);
    let count = (use_totals && count > 0).then(|| format!("({})", count + 1));
    process_label(ui, &n.row, context_only, count.as_deref(), p);
}

/// A process as every list names it: its program icon, its name, an optional note ("(5)" for a
/// collapsed app's processes) and its helper label ("TypeScript server"); hovering the name or the
/// label shows the details tooltip. Shared, so the process list and the Memory page's list look
/// and behave the same.
pub fn process_label(ui: &mut Ui, row: &ProcessRow, dimmed: bool, note: Option<&str>, p: Palette) {
    // The program's icon, 16 points (the exe's 32 px icon, so it's sharp on high-DPI screens). A
    // blank of the same size when there's none yet, so names stay aligned.
    let (slot, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
    if let Some(t) = crate::widgets::icons::icon(ui.ctx(), row.exe_path.as_deref()) {
        egui::Image::new((t, egui::vec2(16.0, 16.0))).paint_at(ui, slot);
    }
    crate::widgets::columns::text_tip(
        ui,
        RichText::new(&row.name).color(if dimmed { p.muted } else { p.text }),
        Some(|ui: &mut Ui| process_tip(ui, row, p)),
    );
    if let Some(n) = note {
        ui.label(RichText::new(n).color(p.muted).size(12.0));
    }
    if let Some(role) = &row.role {
        // The label is a summary of the command line; hovering it shows the whole thing.
        crate::widgets::columns::text_tip(
            ui,
            RichText::new(role).color(p.muted).size(12.0),
            Some(|ui: &mut Ui| process_tip(ui, row, p)),
        );
    }
}

/// Drawn rather than typed: the system font has no triangle glyphs.
fn chevron(ui: &Ui, rect: egui::Rect, open: bool, color: Color32) {
    // Centred on the name's capitals (body text), not the row's middle.
    let y = crate::theme::cap_center_y(ui.painter(), egui::TextStyle::Body.resolve(ui.style()), rect.center().y);
    let c = egui::pos2(rect.center().x, y);
    let s = 3.5;
    let pts = if open {
        vec![c + egui::vec2(-s, -s * 0.5), c + egui::vec2(s, -s * 0.5), c + egui::vec2(0.0, s * 0.7)]
    } else {
        vec![c + egui::vec2(-s * 0.5, -s), c + egui::vec2(-s * 0.5, s), c + egui::vec2(s * 0.7, 0.0)]
    };
    ui.painter().add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
}

fn text(ui: &mut Ui, v: Option<&str>, p: Palette) {
    crate::widgets::columns::text(ui, RichText::new(v.unwrap_or(format::DASH)).color(p.muted).size(12.5));
}

/// Windows base priority number to the name Task Manager uses.
fn priority_name(p: i32) -> &'static str {
    match p {
        ..=5 => "Low",
        6..=7 => "Below normal",
        8..=9 => "Normal",
        10..=12 => "Above normal",
        13..=23 => "High",
        _ => "Realtime",
    }
}

fn tint(v: Option<f64>, max: f64) -> f32 {
    match v {
        Some(v) if max > 0.0 => ((v / max) as f32).clamp(0.0, 1.0) * MAX_TINT,
        _ => 0.0,
    }
}

fn num(ui: &mut Ui, text: String, tint: f32, p: Palette) {
    num_tagged(ui, text, None, tint, p);
}

/// A number cell with an optional small grey tag before the value ("GPU 1"). Returns the cell's
/// response, for a tooltip.
fn num_tagged(ui: &mut Ui, text: String, tag: Option<&str>, tint: f32, p: Palette) -> egui::Response {
    if tint > 0.005 {
        let rect = ui.max_rect().expand2(egui::vec2(4.0, 0.0));
        ui.painter().rect_filled(rect, 0.0, p.accent.gamma_multiply(tint));
    }
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.add_space(6.0);
        ui.label(RichText::new(text).color(p.text));
        if let Some(t) = tag {
            ui.label(RichText::new(t).size(11.5).color(p.muted));
        }
    })
    .response
}

/// The GPU engine of the process using the GPU most within `n` (itself included).
fn busiest_engine(n: &TreeNode) -> Option<&str> {
    let mut best: Option<(&str, f32)> = n.row.gpu_engine.as_deref().zip(n.row.gpu_percent);
    for c in &n.children {
        if let (Some(e), Some(pc)) = (busiest_engine(c), c.totals.gpu_percent) {
            if best.is_none_or(|(_, b)| pc > b) {
                best = Some((e, pc));
            }
        }
    }
    best.map(|(e, _)| e)
}

fn count_desc(n: &TreeNode) -> usize {
    n.children.iter().map(|c| 1 + count_desc(c)).sum()
}
