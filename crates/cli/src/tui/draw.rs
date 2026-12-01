//! Lays out one frame of `pw tui`: the system header, the process table, the key bar, and the
//! box open over them (help, details, end, priority).
use super::canvas::{Canvas, Style};
use super::{App, Col, Hit, Overlay, Region, Row};
use crate::format::{ago, bar, bits, clip, fit, gb, level_char, mb, pct, rate, sparkline, width};
use procwatch_core::actions::Priority;
use procwatch_platform::terminal::Key;
use std::time::Duration;

// 256-colour palette picks that read on both dark and light backgrounds.
const LINE: Style = Style::fg(244);
const ACCENT: Style = Style::fg(39);
const WARM: u8 = 208;
const HOT: u8 = 167;
const DIM: Style = Style::PLAIN.dim();
const BOLD: Style = Style::PLAIN.bold();

/// Smaller than this, the frame says so instead of drawing a squashed table.
const MIN_W: usize = 50;
const MIN_H: usize = 12;
const HEADER_H: usize = 6;
/// How long a message stays in the key bar.
/// How long a message replaces the key bar: short, since the key bar is how keys are found; errors
/// a little longer, to be read.
pub fn status_for(error: bool) -> Duration {
    Duration::from_secs(if error { 4 } else { 2 })
}

/// The app's gauge levels (`widgets/gauge.rs`): accent while calm, orange near the top, red only
/// at it. Steps, not a blend.
fn heat(frac: f32) -> Style {
    match frac {
        f if f < 0.8 => ACCENT,
        f if f < 0.95 => Style::fg(WARM),
        _ => Style::fg(HOT),
    }
}

pub fn frame(app: &mut App, w: usize, h: usize) -> Canvas {
    app.rebuild();
    let mut c = Canvas::new(w, h);
    let mut hits = Vec::new();
    if w < MIN_W || h < MIN_H {
        let msg = format!("pw tui needs {MIN_W}×{MIN_H} (now {w}×{h}) · q quits");
        let x = w.saturating_sub(width(&msg)) / 2;
        c.text(x, h / 2, &msg, BOLD, w);
        app.hits = hits;
        return c;
    }
    header(&mut c, app, w);
    table(&mut c, app, &mut hits, HEADER_H, w, h - HEADER_H - 1);
    key_bar(&mut c, app, &mut hits, h - 1, w);
    app.overlay_scroll = overlay(&mut c, app, &mut hits, w, h);
    app.hits = hits;
    c
}

/// A clickable rectangle, recorded where it is drawn so clicks match what's on screen.
fn hit(hits: &mut Vec<Region>, (x, y, w, h): (usize, usize, usize, usize), hit: Hit) {
    hits.push(Region { x, y, w, h, hit });
}

/// Writes segments left to right on one line, each clipped to what's left.
struct Line<'a> {
    c: &'a mut Canvas,
    x: usize,
    y: usize,
    end: usize,
}

impl Line<'_> {
    fn put(&mut self, s: &str, st: Style) -> &mut Self {
        let max = self.end.saturating_sub(self.x);
        self.x += self.c.text(self.x, self.y, s, st, max);
        self
    }
    fn left(&self) -> usize {
        self.end.saturating_sub(self.x)
    }
}

fn header(c: &mut Canvas, app: &App, w: usize) {
    let snap = &app.snap;
    let s = &snap.system;
    let hw = &snap.hardware;
    let right = if app.paused { "paused".to_string() } else { format!("every {} s  +/-", app.every().as_secs_f32()) };
    c.frame((0, 0, w, HEADER_H), "procwatch", LINE, ACCENT.bold());
    c.text(
        w.saturating_sub(width(&right) + 4),
        0,
        &format!(" {right} "),
        if app.paused { Style::fg(WARM) } else { DIM },
        w,
    );
    let (x, end) = (2, w - 2);
    // Every row's label is 6 wide, so the CPU, core and memory bars start in the same column.
    let bw = ((w - 4) / 5).clamp(10, 20);

    // CPU: bar, percent, temperature, package power.
    let cpu = s.cpu_busy_percent / 100.0;
    let mut l = Line { c, x, y: 1, end };
    let (fill, track) = bar(cpu, bw);
    l.put("CPU   ", BOLD).put(&fill, heat(cpu)).put(&track, DIM).put(&format!(" {:>3.0}%", s.cpu_busy_percent), BOLD);
    if let Some(t) = hw.cpu.package_temp_c {
        l.put(&format!("   {t:.0} °C"), Style::PLAIN);
    }
    if let Some(p) = snap.power.package_w {
        l.put(&format!("   {p:.1} W"), Style::PLAIN).put(" package", DIM);
    }

    // One column per logical processor, then the last minutes of CPU, oldest on the left.
    let mut l = Line { c, x, y: 2, end };
    l.put("Cores ", BOLD);
    let cores = s.per_cpu_percent.len().min(l.left());
    for v in &s.per_cpu_percent[..cores] {
        let f = v / 100.0;
        l.put(&level_char(f.max(0.02)).to_string(), heat(f));
    }
    // Lined up past the end of the CPU bar's percent, when there's room for a useful history.
    let hist_x = x + 6 + (bw + 5).max(cores) + 3;
    if hist_x + 8 + 12 <= end {
        let mut l = Line { c, x: hist_x, y: 2, end };
        l.put("History ", DIM);
        let hist: Vec<f32> = app.cpu_history.iter().map(|v| v / 100.0).collect();
        let n = l.left().min(120);
        l.put(&sparkline(&hist, n), ACCENT);
    }

    // Memory, then the busiest GPU.
    let mem = pct(s.mem_used, s.mem_total) as f32 / 100.0;
    let mut l = Line { c, x, y: 3, end };
    let (fill, track) = bar(mem, bw);
    l.put("Mem   ", BOLD).put(&fill, heat(mem)).put(&track, DIM);
    l.put(&format!(" {:>3.0}%", mem * 100.0), BOLD).put(&format!("   {} / {}", gb(s.mem_used), gb(s.mem_total)), DIM);
    let gpu = hw.gpus.iter().filter_map(|g| g.busy_percent.map(|b| (b, g.power_w))).max_by(|a, b| a.0.total_cmp(&b.0));
    if let Some((busy, power)) = gpu {
        l.put("   GPU ", BOLD).put(&format!("{busy:.0}%"), heat(busy / 100.0));
        if let Some(p) = power {
            l.put(&format!(" · {p:.1} W"), Style::PLAIN);
        }
    }

    // Disks and network summed, and the battery.
    let sum = |v: &mut dyn Iterator<Item = Option<f64>>| v.flatten().reduce(|a, b| a + b);
    let read = sum(&mut hw.disks.iter().map(|d| d.read_bps));
    let write = sum(&mut hw.disks.iter().map(|d| d.write_bps));
    let down = sum(&mut hw.nics.iter().map(|n| n.recv_bps));
    let up = sum(&mut hw.nics.iter().map(|n| n.send_bps));
    let dash = || "-".to_string();
    let mut l = Line { c, x, y: 4, end };
    l.put("Disk  ", BOLD).put("read ", DIM).put(&read.map(rate).unwrap_or_else(dash), Style::PLAIN);
    l.put("  write ", DIM).put(&write.map(rate).unwrap_or_else(dash), Style::PLAIN);
    l.put("   Net ", BOLD).put("↓ ", DIM).put(&down.map(bits).unwrap_or_else(dash), Style::PLAIN);
    l.put("  ↑ ", DIM).put(&up.map(bits).unwrap_or_else(dash), Style::PLAIN);
    if let Some(b) = &hw.battery {
        l.put("   Battery ", BOLD).put(&b.percent.map(|p| format!("{p:.0}%")).unwrap_or_else(dash), Style::PLAIN);
        let state = match b.rate_w {
            Some(r) if r < 0.0 => format!(" · on battery, {:.1} W", -r),
            Some(r) if r > 0.0 => format!(" · charging, {r:.1} W"),
            _ => " · plugged in".into(),
        };
        l.put(&state, DIM);
    }
}

/// Table columns, in display order.
#[derive(Clone, Copy, PartialEq, Debug)]
enum C {
    Pid,
    Name,
    Cpu,
    Mem,
    Disk,
    Net,
    Power,
    Threads,
    User,
    Cmd,
}

impl C {
    fn title(self) -> &'static str {
        match self {
            C::Pid => "PID",
            C::Name => "NAME",
            C::Cpu => "CPU%",
            C::Mem => "MEMORY",
            C::Disk => "DISK",
            C::Net => "NETWORK",
            // Power per process is shared out from the CPU's sensor: an estimate, labelled so.
            C::Power => "W (EST)",
            C::Threads => "THR",
            C::User => "USER",
            C::Cmd => "COMMAND",
        }
    }
    fn right(self) -> bool {
        !matches!(self, C::Name | C::User | C::Cmd)
    }
    fn sort(self) -> Option<Col> {
        Some(match self {
            C::Pid => Col::Pid,
            C::Name => Col::Name,
            C::Cpu => Col::Cpu,
            C::Mem => Col::Mem,
            C::Disk => Col::Disk,
            C::Net => Col::Net,
            C::Power => Col::Power,
            C::Threads => Col::Threads,
            C::User | C::Cmd => return None,
        })
    }
}

/// Column widths for `iw` columns of room: the least important columns go first when it's
/// narrow, the name keeps at least 18, and the command line gets what's left over.
fn columns(iw: usize, net: bool) -> Vec<(C, usize)> {
    let mut fixed = vec![(C::Pid, 7), (C::Cpu, 6), (C::Mem, 9), (C::Disk, 9)];
    if net {
        fixed.push((C::Net, 9));
    }
    fixed.extend([(C::Power, 7), (C::Threads, 5), (C::User, 14)]);
    let used = |f: &[(C, usize)]| f.iter().map(|c| c.1 + 1).sum::<usize>();
    for drop in [C::User, C::Threads, C::Power, C::Net, C::Disk] {
        if iw.saturating_sub(used(&fixed)) >= 18 {
            break;
        }
        fixed.retain(|c| c.0 != drop);
    }
    let mut name = iw.saturating_sub(used(&fixed));
    let mut cmd = 0;
    if name > 36 + 13 {
        cmd = name - 36 - 1;
        name = 36;
    }
    let mut out = vec![fixed[0], (C::Name, name)];
    out.extend_from_slice(&fixed[1..]);
    if cmd > 0 {
        out.push((C::Cmd, cmd));
    }
    out
}

fn table(c: &mut Canvas, app: &mut App, hits: &mut Vec<Region>, y0: usize, w: usize, th: usize) {
    let view = if app.by_app { "by app" } else { "all processes" };
    let mut title = if app.filter.is_empty() {
        format!("Processes · {view} · {}", app.total)
    } else {
        format!("Processes · {view} · {} of {}", app.matches, app.total)
    };
    if app.typing || !app.filter.is_empty() {
        title += &format!(" · filter: {}{}", app.filter, if app.typing { "▏" } else { "" });
    }
    if let (true, Some(r)) = (app.follow, app.selected()) {
        title += &format!(" · following {}", r.name);
    }
    c.frame((0, y0, w, th), &title, LINE, ACCENT.bold());
    let arrow = if app.sort.ascending() != app.reverse { "▲" } else { "▼" };
    let sort = format!(" sorted by {} {arrow} ", app.sort.label());
    c.text(w.saturating_sub(width(&sort) + 2), y0, &sort, DIM, w);

    let iw = w - 2;
    let cols = columns(iw, app.net);
    // What 1–9 and < > step through: the sortable columns as drawn at this width.
    app.sort_cols = cols.iter().filter_map(|c| c.0.sort()).collect();
    // Column titles; the sorted one is marked.
    let mut x = 1;
    for &(col, cw) in &cols {
        let sorted = col.sort() == Some(app.sort);
        let t = if sorted { format!("{}{arrow}", col.title()) } else { col.title().to_string() };
        c.text(x, y0 + 1, &fit(&t, cw, col.right()), if sorted { ACCENT.bold() } else { BOLD }, cw);
        if let Some(s) = col.sort() {
            hit(hits, (x, y0 + 1, cw, 1), Hit::Header(s));
        }
        x += cw + 1;
    }

    let visible = th.saturating_sub(3);
    app.page = visible;
    if app.sel < app.scroll {
        app.scroll = app.sel;
    } else if app.sel >= app.scroll + visible {
        app.scroll = app.sel + 1 - visible;
    }
    app.scroll = app.scroll.min(app.rows.len().saturating_sub(visible));

    if app.rows.is_empty() {
        let msg = if app.snap.processes.is_empty() {
            "Waiting for the first reading…".to_string()
        } else {
            format!("No process matches \"{}\".", app.filter)
        };
        c.text(3, y0 + 3, &msg, DIM, iw.saturating_sub(4));
        return;
    }
    let total_mem = app.snap.system.mem_total.max(1) as f32;
    for (i, r) in app.rows.iter().enumerate().skip(app.scroll).take(visible) {
        let y = y0 + 2 + (i - app.scroll);
        hit(hits, (1, y, iw, 1), Hit::Row(r.pid));
        let mut x = 1;
        for &(col, cw) in &cols {
            cell(c, (x, y, cw), col, r, app.by_app, total_mem);
            // The marker is drawn after the indent, in the name column (see `cell`).
            if col == C::Name && app.by_app && r.has_children && 2 * r.depth + 2 <= cw {
                hit(hits, (x + 2 * r.depth, y, 2, 1), Hit::Marker(r.pid));
            }
            x += cw + 1;
        }
        if i == app.sel {
            c.restyle(1, y, iw, |s| Style { reverse: true, dim: false, fg: None, bold: s.bold });
        }
    }
    // A scroll thumb on the right edge when the list is longer than the box.
    if app.rows.len() > visible && visible > 0 {
        let pos = app.scroll * (visible - 1) / (app.rows.len() - visible).max(1);
        c.text(w - 1, y0 + 2 + pos.min(visible - 1), "┃", ACCENT, 1);
    }
}

/// One cell of the table at column `x`, row `y`, `cw` wide.
fn cell(c: &mut Canvas, (x, y, cw): (usize, usize, usize), col: C, r: &Row, by_app: bool, total_mem: f32) {
    let num = |c: &mut Canvas, s: String, st: Style| {
        c.text(x, y, &fit(&s, cw, true), st, cw);
    };
    match col {
        C::Pid => num(c, r.pid.to_string(), DIM),
        C::Name => {
            let mut l = Line { c, x, y, end: x + cw };
            if by_app {
                let marker = match (r.has_children, r.expanded) {
                    (true, true) => "▾ ",
                    (true, false) => "▸ ",
                    _ => "  ",
                };
                l.put(&"  ".repeat(r.depth), Style::PLAIN).put(marker, DIM);
            }
            let name = clip(&r.name, l.left());
            l.put(&name, Style::PLAIN);
            if by_app && r.count > 1 && !r.expanded {
                l.put(&format!(" ({})", r.count), DIM);
            }
            if let Some(role) = &r.role {
                let role = clip(&format!(" · {role}"), l.left());
                l.put(&role, DIM);
            }
        }
        // One decimal and the unit, as `pw` and the app show them; idle values dimmed, not hidden.
        C::Cpu => match r.cpu {
            Some(v) if v >= 0.05 => num(c, format!("{v:.1}"), heat(v / 100.0 * 1.6)),
            Some(v) => num(c, format!("{v:.1}"), DIM),
            None => num(c, "-".into(), DIM),
        },
        C::Mem => match r.mem {
            // Small amounts stay out of the way instead of all showing green.
            Some(b) if b < 50 << 20 => num(c, mb(b), DIM),
            Some(b) => num(c, mb(b), heat(b as f32 / total_mem * 8.0)),
            None => num(c, "-".into(), DIM),
        },
        // Disk in bytes, network in bits, as the app and Task Manager show them.
        C::Disk | C::Net => {
            let fmt = if col == C::Disk { rate } else { bits };
            match if col == C::Disk { r.disk } else { r.net } {
                Some(v) if v >= 1.0 => num(c, fmt(v), heat((v / 50e6) as f32)),
                Some(v) => num(c, fmt(v), DIM),
                None => num(c, "-".into(), DIM),
            }
        }
        C::Power => match r.power {
            Some(v) if v >= 0.05 => num(c, format!("{v:.1}"), heat(v / 20.0)),
            Some(v) => num(c, format!("{v:.1}"), DIM),
            None => num(c, "-".into(), DIM),
        },
        C::Threads => num(c, r.threads.map(|t| t.to_string()).unwrap_or_else(|| "-".into()), DIM),
        C::User => {
            // "DOMAIN\user" reads as just the user; the domain is in the details.
            let u = r.user.as_deref().map(|u| u.rsplit('\\').next().unwrap_or(u)).unwrap_or("-");
            c.text(x, y, &clip(u, cw), DIM, cw);
        }
        C::Cmd => {
            c.text(x, y, &clip(r.cmd.as_deref().unwrap_or(""), cw), DIM, cw);
        }
    }
}

fn key_bar(c: &mut Canvas, app: &App, hits: &mut Vec<Region>, y: usize, w: usize) {
    if let Some((msg, error, at)) = &app.status {
        if at.elapsed() < status_for(*error) {
            c.text(1, y, msg, if *error { Style::fg(HOT).bold() } else { ACCENT }, w - 2);
            return;
        }
    }
    let toggle = if app.by_app { "all processes" } else { "by app" };
    let pause = if app.paused { "resume" } else { "pause" };
    // Each item: the key shown, what it does, and the key a click on it presses (none: a hint).
    let ch = Key::Char;
    let keys: Vec<(&str, &str, Option<Key>)> = match &app.overlay {
        Overlay::End { .. } => vec![("y", "end it", Some(ch('y'))), ("any other key", "cancel", Some(Key::Esc))],
        Overlay::Priority { .. } => {
            vec![("↑↓", "choose", None), ("enter", "set", Some(Key::Enter)), ("esc", "cancel", Some(Key::Esc))]
        }
        Overlay::Help => vec![("any key", "close", Some(Key::Esc))],
        _ if app.typing => vec![
            ("type", "to filter", None),
            ("↑↓", "select", None),
            ("enter", "keep", Some(Key::Enter)),
            ("esc", "clear", Some(Key::Esc)),
        ],
        // The most used only, most used first: a narrow window drops the end, and `?` has them all.
        _ => vec![
            ("?", "all keys", Some(ch('?'))),
            ("q", "quit", Some(ch('q'))),
            ("/", "filter", Some(ch('/'))),
            ("enter", if app.by_app { "open" } else { "info" }, Some(Key::Enter)),
            ("s", "sort", Some(ch('s'))),
            ("t", toggle, Some(ch('t'))),
            ("k", "end", Some(ch('k'))),
            ("p", "priority", Some(ch('p'))),
            ("f", if app.follow { "unfollow" } else { "follow" }, Some(ch('f'))),
            ("space", pause, Some(ch(' '))),
        ],
    };
    let mut x = 1;
    for (k, label, press) in keys {
        let need = width(k) + 1 + width(label) + 2;
        if x + need > w {
            break;
        }
        if let Some(p) = press {
            hit(hits, (x, y, need - 2, 1), Hit::Key(p));
        }
        x += c.text(x, y, k, ACCENT.bold(), w);
        x += c.text(x, y, &format!(" {label}  "), Style::PLAIN, w);
    }
}

/// A box of `size` centred in the `w`×`h` screen; returns the inside's top-left corner and size.
/// Clicks inside it land on it, not on the table underneath.
fn centred(
    c: &mut Canvas,
    hits: &mut Vec<Region>,
    (w, h): (usize, usize),
    (bw, bh): (usize, usize),
    title: &str,
) -> (usize, usize, usize, usize) {
    let bw = bw.min(w - 2);
    let bh = bh.min(h - 2);
    let (x, y) = ((w - bw) / 2, (h - bh) / 2);
    c.clear(x, y, bw, bh);
    c.frame((x, y, bw, bh), title, ACCENT, ACCENT.bold());
    hit(hits, (x, y, bw, bh), Hit::Inside);
    (x + 2, y + 1, bw - 4, bh - 2)
}

/// The first line to show of `len` lines in `ih` rows, scrolled by `scroll` (clamped).
fn first_line(len: usize, ih: usize, scroll: usize) -> usize {
    scroll.min(len.saturating_sub(ih))
}

/// Draws the open box; returns its scroll position, clamped to what it holds.
fn overlay(c: &mut Canvas, app: &App, hits: &mut Vec<Region>, w: usize, h: usize) -> usize {
    match &app.overlay {
        Overlay::None => 0,
        Overlay::Help => help(c, hits, (w, h), app.overlay_scroll),
        Overlay::Details => details(c, app, hits, (w, h)),
        Overlay::End { target, name, tree } => {
            let mut lines = vec![(format!("End {name} (PID {})", target.0), BOLD)];
            match tree {
                Some(t) if !t.is_empty() => lines.push((format!("and the {} processes it started?", t.len()), BOLD)),
                _ => lines[0].0.push('?'),
            }
            if procwatch_core::actions::is_critical(name) {
                lines.push((String::new(), DIM));
                lines.push(("It's a core system process: ending it can crash".into(), Style::fg(HOT).bold()));
                lines.push(("or sign out the PC.".into(), Style::fg(HOT).bold()));
            }
            lines.push((String::new(), DIM));
            let bw = lines.iter().map(|l| width(&l.0)).max().unwrap_or(0).max(30) + 6;
            let (x, y, iw, ih) = centred(c, hits, (w, h), (bw, lines.len() + 3), "End task");
            for (i, (s, st)) in lines.iter().take(ih).enumerate() {
                c.text(x, y + i, s, *st, iw);
            }
            // Two buttons; any other key (or a click outside the box) also cancels.
            let by = y + lines.len();
            if lines.len() < ih {
                let yes = c.text(x, by, " y  End it ", Style::fg(HOT).bold(), iw);
                hit(hits, (x, by, yes, 1), Hit::Key(Key::Char('y')));
                let no = c.text(x + yes + 2, by, " esc  Cancel ", ACCENT.bold(), iw.saturating_sub(yes + 2));
                hit(hits, (x + yes + 2, by, no, 1), Hit::Key(Key::Esc));
            }
            0
        }
        Overlay::Priority { name, choice, .. } => {
            let title = format!("Priority · {}", clip(name, 30));
            let (x, y, iw, ih) = centred(c, hits, (w, h), (36, Priority::ALL.len() + 2), &title);
            for (i, p) in Priority::ALL.iter().enumerate().take(ih) {
                c.text(x, y + i, &format!("{}  {}", i + 1, p.label()), Style::PLAIN, iw);
                hit(hits, (x - 1, y + i, iw + 2, 1), Hit::Choice(i));
                if i == *choice {
                    c.restyle(x - 1, y + i, iw + 2, |s| Style { reverse: true, ..s });
                }
            }
            0
        }
    }
}

fn help(c: &mut Canvas, hits: &mut Vec<Region>, screen: (usize, usize), scroll: usize) -> usize {
    // "#" marks a heading. Every key is here; the bottom bar shows only the most used.
    const KEYS: &[(&str, &str)] = &[
        ("#", "Move"),
        ("↑ ↓", "one row"),
        ("PgUp PgDn", "a page (Ctrl or Shift: half a page)"),
        ("Home End  Ctrl+↑ ↓  g G", "the top / the bottom"),
        ("f", "follow the selected process as the list re-sorts"),
        ("#", "Find and sort"),
        ("/", "filter by name, app, PID or command line"),
        ("", "enter keeps it · esc clears · ctrl+u empties · backspace closes"),
        ("esc", "clear the filter (esc never quits)"),
        ("s S  tab", "sort by the next / previous column"),
        ("< >", "sort by the column to the left / right"),
        ("1 – 9", "sort by the Nth column on screen"),
        ("r", "reverse the sort"),
        ("#", "View"),
        ("t", "group by app, or every process on its own"),
        ("→ ←", "by app: open / close (← goes up); all: next / previous sort"),
        ("enter", "by app: open or close; otherwise details"),
        ("e E", "open all / close all apps"),
        ("i", "details: command line, path, parent, user…"),
        ("+ -", "update less / more often (0.5 – 10 s)"),
        ("space", "pause or resume"),
        ("#", "Act"),
        ("k", "end the process (asks first)"),
        ("K", "end it and the processes it started"),
        ("p", "change its priority"),
        ("c C", "copy its command line / its PID"),
        ("#", "Mouse"),
        ("click", "select a row, sort by a column, press a key in the bottom bar"),
        ("double-click", "open (like enter) · ▸ opens an app · right-click: priority"),
        ("wheel", "scroll · Shift+drag selects text"),
        ("", ""),
        ("? · q  ctrl+c", "this help · quit"),
        ("", "Sort, view and update rate are kept for next time."),
        ("", "Actions refused for lack of rights ask for administrator permission."),
    ];
    let (x, y, iw, ih) = centred(c, hits, screen, (84, KEYS.len() + 2), "Keys (wheel scrolls)");
    let first = first_line(KEYS.len(), ih, scroll);
    for (i, (k, d)) in KEYS.iter().skip(first).enumerate().take(ih) {
        if *k == "#" {
            c.text(x, y + i, d, BOLD, iw);
            continue;
        }
        c.text(x, y + i, k, ACCENT.bold(), iw);
        c.text(x + 26, y + i, d, Style::PLAIN, iw.saturating_sub(26));
    }
    first
}

/// Splits `s` into pieces of at most `w` columns.
fn wrap(s: &str, w: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for ch in s.chars() {
        let cw = crate::format::char_width(ch);
        if used + cw > w.max(1) {
            out.push(String::new());
            used = 0;
        }
        out.last_mut().unwrap().push(ch);
        used += cw;
    }
    out
}

fn details(c: &mut Canvas, app: &App, hits: &mut Vec<Region>, (w, h): (usize, usize)) -> usize {
    let Some(sel) = app.selected() else { return 0 };
    let Some(p) = app.snap.processes.iter().find(|p| p.pid == sel.pid) else {
        let (x, y, iw, _) = centred(c, hits, (w, h), (40, 3), "Details");
        c.text(x, y, "That process has exited.", DIM, iw);
        return 0;
    };
    let mut facts: Vec<(&str, String)> = vec![("Name", p.name.clone())];
    facts.extend(p.role.clone().map(|r| ("App", r)));
    facts.extend(p.details.description.clone().map(|d| ("Description", d)));
    facts.push(("PID", p.pid.to_string()));
    if let Some(parent) = p.parent {
        let pname = app.snap.processes.iter().find(|q| q.pid == parent).map(|q| q.name.as_str());
        facts.push(("Parent", format!("{parent} {}", pname.unwrap_or("(exited)"))));
    }
    if let Some(u) = &p.details.user {
        let admin = if p.details.elevated == Some(true) { " (administrator)" } else { "" };
        facts.push(("User", format!("{u}{admin}")));
    }
    if let Some(age) = p.start_time.and_then(procwatch_core::rates::process_age) {
        facts.push(("Started", format!("{} ago", ago(age))));
    }
    if p.status == procwatch_core::model::Status::Suspended {
        facts.push(("Status", "Suspended".into()));
    }
    facts.extend(p.threads.map(|t| ("Threads", t.to_string())));
    facts.extend(p.handles.map(|t| ("Handles", t.to_string())));
    facts.extend(p.base_priority.and_then(Priority::from_base).map(|pr| ("Priority", pr.label().to_string())));
    facts.extend(p.cpu_percent.map(|v| ("CPU", format!("{v:.1}%"))));
    if let Some(b) = p.private_bytes {
        let ws = p.working_set.map(|w| format!(" · {} working set", mb(w))).unwrap_or_default();
        facts.push(("Memory", format!("{} private{ws}", mb(b))));
    }
    facts.extend(p.disk_bps.map(|v| ("Disk", rate(v))));
    if app.net {
        facts.extend(p.net_bps.map(|v| ("Network", bits(v))));
    }
    facts.extend(p.power_watts.map(|v| ("Power (Est.)", format!("{v:.1} W"))));
    facts.extend(p.exe_path.as_ref().map(|e| ("Path", e.display().to_string())));
    facts.extend(p.cmdline.clone().map(|cl| ("Command", cl)));

    const LABEL: usize = 14;
    let bw = (w - 2).min(100);
    let vw = bw.saturating_sub(4 + LABEL).max(1);
    let lines: Vec<(&str, String)> = facts
        .iter()
        .flat_map(|(k, v)| {
            wrap(v, vw).into_iter().enumerate().map(move |(i, part)| (if i == 0 { *k } else { "" }, part))
        })
        .collect();
    let title = format!("Details · {}", clip(&p.name, 40));
    let (x, y, iw, ih) = centred(c, hits, (w, h), (bw, lines.len() + 2), &title);
    let first = first_line(lines.len(), ih, app.overlay_scroll);
    for (i, (k, v)) in lines.iter().skip(first).enumerate().take(ih) {
        c.text(x, y + i, k, DIM, LABEL.min(iw));
        c.text(x + LABEL, y + i, v, Style::PLAIN, iw.saturating_sub(LABEL));
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;
    use procwatch_core::model::ProcessRow;
    use std::sync::Arc;

    // A layout that subtracts past zero on a small window panics, and a panic in the TUI used to
    // leave the terminal in raw mode; a wide (CJK) name cut by a column edge shifted the rest of the
    // row. Every size and every box must draw rows exactly as wide as the window.
    #[test]
    fn any_size_draws_full_rows() {
        let opts = crate::args::parse(std::iter::empty()).unwrap();
        let mut app = App::new(&opts);
        let mut snap = procwatch_core::model::Snapshot::empty();
        snap.system.mem_total = 16 << 30;
        snap.system.per_cpu_percent = vec![50.0; 64];
        snap.processes = (1..40)
            .map(|pid| ProcessRow {
                pid,
                parent: Some(pid / 2),
                name: if pid % 3 == 0 {
                    "ファイルエクスプローラー拡張ホスト.exe".into()
                } else {
                    format!("p{pid}.exe")
                },
                role: Some("Next.js dev".into()),
                cpu_percent: Some(pid as f32),
                private_bytes: Some((pid as u64) << 24),
                cmdline: Some("\"C:\\プログラム\\x.exe\" --flag ".repeat(20)),
                ..Default::default()
            })
            .collect();
        app.snap = Arc::new(snap);
        let overlays = [
            Overlay::None,
            Overlay::Help,
            Overlay::Details,
            Overlay::End { target: (3, None), name: "csrss.exe".into(), tree: Some(vec![(4, None)]) },
            Overlay::Priority { target: (3, None), name: "ファイル".repeat(20), choice: 5 },
        ];
        for (w, h) in [(1, 1), (20, 5), (49, 30), (50, 12), (51, 13), (80, 24), (133, 41), (300, 80)] {
            for o in &overlays {
                app.overlay = o.clone();
                for by_app in [true, false] {
                    app.by_app = by_app;
                    app.sel = 7;
                    let c = frame(&mut app, w, h);
                    for y in 0..h {
                        assert_eq!(width(&c.row(y)), w, "{w}×{h} row {y} with {o:?}: {:?}", c.row(y));
                    }
                }
            }
        }
    }

    fn snap_of(cpu: &[(u32, f32)]) -> Arc<procwatch_core::model::Snapshot> {
        let mut s = procwatch_core::model::Snapshot::empty();
        s.system.mem_total = 16 << 30;
        s.processes = cpu
            .iter()
            .map(|&(pid, c)| ProcessRow {
                pid,
                name: format!("p{pid}.exe"),
                cpu_percent: Some(c),
                ..Default::default()
            })
            .collect();
        Arc::new(s)
    }

    // Seen in use: the selection followed whichever process was busiest in the first quick reading;
    // when it went idle and sank in the CPU sort, the view scrolled down after it, showing only
    // idle processes. Until the user picks a row, the top row stays selected and in view.
    #[test]
    fn untouched_selection_stays_at_the_top() {
        let opts = crate::args::parse(std::iter::empty()).unwrap();
        let mut app = App::new(&opts);
        app.snap = snap_of(&[(5, 90.0), (6, 1.0)]);
        frame(&mut app, 80, 20);
        let mut later: Vec<(u32, f32)> = (10..100).map(|p| (p, p as f32 / 10.0)).collect();
        later.push((5, 0.0));
        app.snap = snap_of(&later);
        frame(&mut app, 80, 20);
        assert_eq!((app.sel, app.scroll), (0, 0));
        assert_eq!(app.rows[0].pid, 99, "busiest first");
    }

    // A view saved from an administrator session can be sorted by network; reopened without
    // per-process network that column isn't drawn, so the list would be sorted by an invisible
    // column of zeros (and 1–9 / < > couldn't find the current one). It must fall back to CPU.
    #[test]
    fn saved_network_sort_without_network_falls_back() {
        let opts = crate::args::parse(std::iter::empty()).unwrap();
        let saved = procwatch_core::settings::TerminalView { sort: "network".into(), ..Default::default() };
        let app = App::with_view(&opts, &saved);
        let expected = if procwatch_platform::caps().process_network { Col::Net } else { Col::Cpu };
        assert_eq!(app.sort, expected);
        let bogus = procwatch_core::settings::TerminalView { sort: "colour".into(), ..Default::default() };
        assert_eq!(App::with_view(&opts, &bogus).sort, Col::Cpu);
    }

    // Clicks are matched against the last frame drawn; a snapshot can shrink the list before the
    // next frame. A click on a row that's gone must not select a wrong or missing row (or panic).
    #[test]
    fn click_on_a_row_that_has_gone() {
        let opts = crate::args::parse(std::iter::empty()).unwrap();
        let mut app = App::new(&opts);
        app.snap = snap_of(&(1..30).map(|p| (p, p as f32)).collect::<Vec<_>>());
        frame(&mut app, 80, 30);
        let last = *app.hits.iter().rfind(|r| matches!(r.hit, Hit::Row(_))).unwrap();
        app.snap = snap_of(&[(1, 1.0), (2, 2.0)]);
        let m = procwatch_platform::terminal::Mouse {
            x: last.x as u16 + 3,
            y: last.y as u16,
            kind: procwatch_platform::terminal::MouseKind::Double,
        };
        app.key(Key::Mouse(m), &mut |_| {});
        assert!(app.sel < app.rows.len());
        assert_eq!(app.overlay, Overlay::None, "no details box for a process that isn't listed");
    }
}
