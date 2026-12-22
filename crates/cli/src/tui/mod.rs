//! `pw tui`: a live full-screen view of the system and its processes that you can act on, with
//! the same collector and the same actions as the app. Draws only when a snapshot arrives or a key
//! is pressed; otherwise it waits.
mod canvas;
mod draw;

use crate::actions::{self, Target};
use crate::args::{Options, Sort};
use procwatch_core::actions::Priority;
use procwatch_core::history::History;
use procwatch_core::model::{Pid, ProcessRow, Snapshot};
use procwatch_core::tree::{group_by_app, Totals, TreeNode};
use procwatch_platform::terminal::{self, Key, Mouse, MouseKind};
use std::collections::HashSet;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// Columns the table can be sorted by, in the order `s` steps through them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Col {
    Cpu,
    Mem,
    Disk,
    Net,
    Power,
    Threads,
    Pid,
    Name,
}

impl Col {
    const ORDER: [Col; 8] = [Col::Cpu, Col::Mem, Col::Disk, Col::Net, Col::Power, Col::Threads, Col::Pid, Col::Name];

    pub fn label(self) -> &'static str {
        match self {
            Col::Cpu => "CPU",
            Col::Mem => "memory",
            Col::Disk => "disk",
            Col::Net => "network",
            Col::Power => "power",
            Col::Threads => "threads",
            Col::Pid => "PID",
            Col::Name => "name",
        }
    }

    /// Its name in the settings file.
    fn key(self) -> &'static str {
        match self {
            Col::Cpu => "cpu",
            Col::Mem => "memory",
            Col::Disk => "disk",
            Col::Net => "network",
            Col::Power => "power",
            Col::Threads => "threads",
            Col::Pid => "pid",
            Col::Name => "name",
        }
    }

    /// Text columns read best A→Z, numbers biggest first.
    fn ascending(self) -> bool {
        matches!(self, Col::Pid | Col::Name)
    }
}

/// One line of the table: an app with its totals, or a single process.
pub struct Row {
    pub pid: Pid,
    pub start: Option<u64>,
    pub name: String,
    pub role: Option<String>,
    pub depth: usize,
    pub has_children: bool,
    pub expanded: bool,
    /// Processes in this row (itself and the ones inside it).
    pub count: usize,
    pub cpu: Option<f32>,
    pub mem: Option<u64>,
    pub disk: Option<f64>,
    pub net: Option<f64>,
    pub power: Option<f32>,
    pub threads: Option<u32>,
    pub user: Option<String>,
    pub cmd: Option<String>,
}

/// What's open over the table.
#[derive(Clone, PartialEq, Debug)]
pub enum Overlay {
    None,
    Help,
    Details,
    /// Ending a process: the target, its name, and the processes it started (deepest first) when
    /// ending the tree.
    End {
        target: Target,
        name: String,
        tree: Option<Vec<Target>>,
    },
    /// The priority menu on a process, with the highlighted choice.
    Priority {
        target: Target,
        name: String,
        choice: usize,
    },
}

pub struct App {
    pub snap: Arc<Snapshot>,
    pub cpu_history: History<f32>,
    pub sort: Col,
    pub reverse: bool,
    pub by_app: bool,
    pub expanded: HashSet<Pid>,
    pub filter: String,
    pub typing: bool,
    pub sel: usize,
    pub scroll: usize,
    sel_pid: Option<Pid>,
    /// The selection follows its process when the list re-sorts, once the user has picked one.
    /// Before that it stays on the first row: following whatever happened to be first at start-up
    /// dragged the view down among idle processes as soon as the sort settled.
    follow: bool,
    pub overlay: Overlay,
    /// How far the help or details box is scrolled (the wheel); clamped while drawing.
    pub overlay_scroll: usize,
    /// What's clickable in the last frame drawn, in drawing order (later ones lie on top).
    pub hits: Vec<Region>,
    pub status: Option<(String, bool, Instant)>,
    pub paused: bool,
    pub rows: Vec<Row>,
    /// Table rows that fit on screen, for PgUp/PgDn; set while drawing.
    pub page: usize,
    /// Per-process network can be measured here.
    pub net: bool,
    /// The collector's interval in ms, shared with it so `+`/`-` take effect at once.
    pub interval: Arc<AtomicU64>,
    /// Top-level rows before and after the filter ("12 of 230").
    pub total: usize,
    pub matches: usize,
    /// Rows that can be opened (by app), for expand all.
    openable: Vec<Pid>,
    /// The sortable columns on screen, left to right; set while drawing.
    pub sort_cols: Vec<Col>,
}

/// What a click on part of the screen does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hit {
    /// A process row, by PID: the list may have changed since it was drawn.
    Row(Pid),
    /// The ▸/▾ in front of an app.
    Marker(Pid),
    Header(Col),
    /// Does what the key does (the key bar, the end-task box).
    Key(Key),
    /// A line of the priority menu.
    Choice(usize),
    /// Inside an open box but on nothing in particular.
    Inside,
}

/// A clickable rectangle of the last frame.
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub hit: Hit,
}

enum Event {
    Snap(Arc<Snapshot>),
    Key(Key),
}

enum Flow {
    Go,
    Quit,
}

pub fn run(o: &Options) -> i32 {
    let guard = match terminal::Guard::enter() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("pw tui: {e}");
            return 1;
        }
    };
    // A panic's message would be printed on the alternate screen and vanish with it: leave it first.
    // Unwinding then drops the guard, which puts the keyboard mode back.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        terminal::leave_screen();
        default_hook(info);
    }));

    let (tx, rx) = mpsc::channel::<Event>();
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (tx, stop) = (tx.clone(), stop.clone());
        // Keys on their own thread, so the loop below sleeps until either a key or data arrives.
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if let Some(k) = terminal::poll_key(Duration::from_millis(500)) {
                    if tx.send(Event::Key(k)).is_err() {
                        break;
                    }
                }
            }
        });
    }
    let mut app = App::new(o);
    let collector = crate::spawn_collector(app.interval.clone(), move |s| {
        let _ = tx.send(Event::Snap(s));
    });
    let color = std::env::var_os("NO_COLOR").is_none();
    let mut out = std::io::stdout();
    'run: loop {
        // Sleep until a key or data arrives, or until a message is due to go (otherwise it would
        // stay up until the next redraw: forever while paused, or 10 s at the slowest rate).
        let due = app.status.as_ref().map(|(_, error, at)| draw::status_for(*error).saturating_sub(at.elapsed()));
        let first = match due {
            Some(d) => match rx.recv_timeout(d) {
                Ok(ev) => ev,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    app.status = None;
                    draw_now(&mut app, color, &mut out);
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(ev) => ev,
                Err(_) => break,
            },
        };
        // Handle everything already waiting (a paste, a burst of keys), then draw once.
        let mut next = Some(first);
        let mut changed = false;
        while let Some(ev) = next.take() {
            let flow = match ev {
                Event::Snap(s) => {
                    changed |= app.take(s);
                    Flow::Go
                }
                Event::Key(k) => {
                    changed = true;
                    app.key(k, &mut |app| draw_now(app, color, &mut out))
                }
            };
            if let Flow::Quit = flow {
                break 'run;
            }
            next = rx.try_recv().ok();
        }
        if changed {
            draw_now(&mut app, color, &mut out);
        }
    }
    stop.store(true, Ordering::Relaxed);
    collector.stop();
    drop(guard);
    app.save_view();
    0
}

fn draw_now(app: &mut App, color: bool, out: &mut impl Write) {
    let (w, h) = terminal::size();
    let frame = draw::frame(app, w as usize, h as usize);
    let _ = out.write_all(frame.render(color).as_bytes());
    let _ = out.flush();
}

impl App {
    /// The view from the command line, or else as it was last left (`settings.terminal`).
    pub fn new(o: &Options) -> Self {
        let saved = if cfg!(test) {
            Default::default()
        } else {
            procwatch_core::settings::load(&procwatch_core::settings::default_path()).terminal
        };
        Self::with_view(o, &saved)
    }

    fn with_view(o: &Options, saved: &procwatch_core::settings::TerminalView) -> Self {
        let net = procwatch_platform::caps().process_network;
        // Options left at their defaults defer to the saved view.
        let sort = match o.sort {
            Sort::Cpu => Col::ORDER.into_iter().find(|c| c.key() == saved.sort).unwrap_or(Col::Cpu),
            Sort::Mem => Col::Mem,
            Sort::Power => Col::Power,
            Sort::Disk => Col::Disk,
            Sort::Net => Col::Net,
        };
        let sort = if sort == Col::Net && !net { Col::Cpu } else { sort };
        let every = if o.every == Duration::from_secs(1) {
            saved.refresh_ms.clamp(500, 10_000)
        } else {
            o.every.as_millis() as u64
        };
        App {
            snap: Arc::new(Snapshot::empty()),
            cpu_history: History::new(procwatch_core::history::SYSTEM_HISTORY_LEN),
            sort,
            reverse: o.sort == Sort::Cpu && saved.reverse,
            by_app: !o.flat && saved.by_app,
            expanded: HashSet::new(),
            filter: String::new(),
            typing: false,
            sel: 0,
            scroll: 0,
            sel_pid: None,
            follow: false,
            overlay: Overlay::None,
            overlay_scroll: 0,
            hits: Vec::new(),
            status: None,
            paused: false,
            rows: Vec::new(),
            page: 10,
            net,
            interval: Arc::new(AtomicU64::new(every)),
            total: 0,
            matches: 0,
            openable: Vec::new(),
            sort_cols: Vec::new(),
        }
    }

    pub fn every(&self) -> Duration {
        Duration::from_millis(self.interval.load(Ordering::Relaxed))
    }

    /// Keeps the view for next time. Reads the file fresh so nothing else in it is overwritten.
    /// (A procwatch window open meanwhile writes back the view it loaded when it started.)
    fn save_view(&self) {
        let path = procwatch_core::settings::default_path();
        let mut s = procwatch_core::settings::load(&path);
        let view = procwatch_core::settings::TerminalView {
            sort: self.sort.key().into(),
            reverse: self.reverse,
            by_app: self.by_app,
            refresh_ms: self.interval.load(Ordering::Relaxed),
        };
        if s.terminal != view {
            s.terminal = view;
            let _ = procwatch_core::settings::save(&path, &s);
        }
    }

    /// A new snapshot; false when paused (nothing to redraw).
    fn take(&mut self, s: Arc<Snapshot>) -> bool {
        // Paused: keep showing the moment it was paused at (numbers and history alike).
        if self.paused {
            return false;
        }
        self.cpu_history.push(s.system.cpu_busy_percent);
        self.snap = s;
        true
    }

    /// Rebuilds the table from the snapshot with the current view, keeping the same process
    /// selected when it's still there.
    pub fn rebuild(&mut self) {
        let procs: Vec<ProcessRow> = self.snap.processes.iter().filter(|r| r.pid != 0).cloned().collect();
        let nodes = if self.by_app { group_by_app(&procs) } else { procs.into_iter().map(leaf).collect() };
        self.total = nodes.len();
        let mut nodes = procwatch_core::view::search(&nodes, &self.filter).nodes;
        self.matches = nodes.len();
        sort_nodes(&mut nodes, self.sort, self.reverse);
        self.openable.clear();
        openable(&nodes, &mut self.openable);
        let visible = procwatch_core::view::visible_rows(&nodes, &self.expanded, false);
        self.rows = visible.iter().map(|v| row(v.node, v.depth, v.has_children, v.expanded)).collect();
        // Following: the selection moves with its process. Otherwise it keeps its place in the
        // list, so the top row stays selected and in view while the sort settles.
        if self.follow {
            match self.sel_pid.and_then(|p| self.rows.iter().position(|r| r.pid == p)) {
                Some(i) => self.sel = i,
                None => {
                    self.follow = false;
                    self.say("The followed process has gone.", false);
                }
            }
        }
        self.sel = self.sel.min(self.rows.len().saturating_sub(1));
        self.sel_pid = self.rows.get(self.sel).map(|r| r.pid);
    }

    pub fn selected(&self) -> Option<&Row> {
        self.rows.get(self.sel)
    }

    fn select(&mut self, i: isize) {
        let last = self.rows.len().saturating_sub(1) as isize;
        self.sel = i.clamp(0, last.max(0)) as usize;
        self.sel_pid = self.rows.get(self.sel).map(|r| r.pid);
    }

    /// Selects the row of `pid`; false when it's no longer listed.
    fn select_pid(&mut self, pid: Pid) -> bool {
        match self.rows.iter().position(|r| r.pid == pid) {
            Some(i) => {
                self.select(i as isize);
                true
            }
            None => false,
        }
    }

    /// The sort column, by its place among the columns on screen (`<` `>` and 1–9).
    fn sort_by_place(&mut self, place: impl FnOnce(Option<usize>, usize) -> Option<usize>) {
        let cols = &self.sort_cols;
        let now = cols.iter().position(|c| *c == self.sort);
        if let Some(c) = place(now, cols.len()).and_then(|i| cols.get(i)).copied() {
            if c != self.sort {
                self.sort = c;
                self.reverse = false;
            }
        }
    }

    /// The refresh interval one step faster or slower; the collector picks it up at its next pass.
    fn change_interval(&mut self, slower: bool) {
        const STEPS: [u64; 7] = [500, 1000, 2000, 3000, 5000, 7000, 10000];
        let now = self.interval.load(Ordering::Relaxed);
        let i = STEPS.iter().position(|&s| s >= now).unwrap_or(STEPS.len() - 1);
        let next = if slower { STEPS[(i + 1).min(STEPS.len() - 1)] } else { STEPS[i.saturating_sub(1)] };
        self.interval.store(next, Ordering::Relaxed);
        self.say(format!("Updating every {} s.", next as f32 / 1000.0), false);
    }

    fn copy(&mut self, pid_only: bool) {
        let Some(r) = self.selected() else { return };
        let (text, what) = match (&r.cmd, pid_only) {
            (_, true) => (r.pid.to_string(), format!("PID {}", r.pid)),
            (Some(cmd), false) => (cmd.clone(), format!("{}'s command line", r.name)),
            (None, false) => {
                let msg = format!("{} has no command line to copy (C copies the PID).", r.name);
                self.say(msg, true);
                return;
            }
        };
        match procwatch_platform::copy_text(&text) {
            Ok(()) => self.say(format!("Copied {what}."), false),
            Err(e) => self.say(e.to_string(), true),
        }
    }

    /// A click or wheel turn on whatever the last frame drew there.
    fn mouse(&mut self, m: Mouse, redraw: &mut dyn FnMut(&mut App)) -> Flow {
        self.rebuild();
        let (x, y) = (m.x as usize, m.y as usize);
        let hit =
            self.hits.iter().rev().find(|r| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h).map(|r| r.hit);
        let wheel = match m.kind {
            MouseKind::WheelUp => Some(-3),
            MouseKind::WheelDown => Some(3),
            _ => None,
        };
        if let Some(step) = wheel {
            match &self.overlay {
                Overlay::Help | Overlay::Details => {
                    self.overlay_scroll = self.overlay_scroll.saturating_add_signed(step);
                }
                Overlay::Priority { .. } => return self.key(if step < 0 { Key::Up } else { Key::Down }, redraw),
                Overlay::End { .. } => {}
                Overlay::None => self.select(self.sel as isize + step),
            }
            return Flow::Go;
        }
        let click = matches!(m.kind, MouseKind::Left | MouseKind::Double);
        if self.overlay != Overlay::None {
            // A box is open: its choices and the key bar work; a click elsewhere closes it.
            return match hit {
                Some(Hit::Key(k)) if click => self.key(k, redraw),
                Some(Hit::Choice(i)) if click => self.key(Key::Char((b'1' + i as u8) as char), redraw),
                Some(Hit::Inside | Hit::Key(_) | Hit::Choice(_)) => Flow::Go,
                _ => self.key(Key::Esc, redraw),
            };
        }
        match hit {
            Some(Hit::Key(k)) if click => self.key(k, redraw),
            Some(Hit::Header(col)) if click => {
                if self.sort == col {
                    self.reverse = !self.reverse;
                } else {
                    self.sort = col;
                    self.reverse = false;
                }
                Flow::Go
            }
            Some(Hit::Marker(pid)) if click => {
                if self.select_pid(pid) {
                    self.toggle(pid);
                }
                Flow::Go
            }
            Some(Hit::Row(pid)) if self.select_pid(pid) => match m.kind {
                MouseKind::Double => self.key(Key::Enter, redraw),
                MouseKind::Right => {
                    self.ask_priority();
                    Flow::Go
                }
                _ => Flow::Go,
            },
            _ => Flow::Go,
        }
    }

    fn cycle_sort(&mut self, forward: bool) {
        let order: Vec<Col> = Col::ORDER.into_iter().filter(|c| *c != Col::Net || self.net).collect();
        let i = order.iter().position(|c| *c == self.sort).unwrap_or(0);
        let n = order.len();
        self.sort = order[if forward { (i + 1) % n } else { (i + n - 1) % n }];
        self.reverse = false;
    }

    pub fn say(&mut self, msg: impl Into<String>, error: bool) {
        self.status = Some((msg.into(), error, Instant::now()));
    }

    /// Reacts to a key. `redraw` shows a message before an action that may block (the permission
    /// prompt waits for the user).
    fn key(&mut self, k: Key, redraw: &mut dyn FnMut(&mut App)) -> Flow {
        if k == Key::CtrlC {
            return Flow::Quit;
        }
        if k == Key::Resize {
            return Flow::Go;
        }
        if let Key::Mouse(m) = k {
            return self.mouse(m, redraw);
        }
        if matches!(self.overlay, Overlay::Help | Overlay::Details) {
            let step = match k {
                Key::Up => -1,
                Key::Down => 1,
                Key::PageUp | Key::HalfPageUp => -10,
                Key::PageDown | Key::HalfPageDown => 10,
                _ => 0,
            };
            // Help scrolls with the arrows; details keep them for moving between processes.
            if step != 0 && self.overlay == Overlay::Help {
                self.overlay_scroll = self.overlay_scroll.saturating_add_signed(step);
                return Flow::Go;
            }
        }
        self.overlay_scroll = 0;
        self.rebuild();
        match std::mem::replace(&mut self.overlay, Overlay::None) {
            Overlay::None => {}
            Overlay::Help => return Flow::Go,
            Overlay::Details => match k {
                Key::Esc | Key::Enter | Key::Char('i' | 'q') => return Flow::Go,
                _ => self.overlay = Overlay::Details,
            },
            Overlay::End { target, name, tree } => {
                if k == Key::Char('y') || k == Key::Char('Y') {
                    self.say(format!("Ending {name}…"), false);
                    redraw(self);
                    let r = actions::end(target, tree.as_deref().unwrap_or(&[]));
                    self.report(r, format!("Ended {name} (PID {}).", target.0));
                } else {
                    self.say("Nothing ended.", false);
                }
                return Flow::Go;
            }
            Overlay::Priority { target, name, choice } => {
                let n = Priority::ALL.len();
                let choice = match k {
                    Key::Up => (choice + n - 1) % n,
                    Key::Down => (choice + 1) % n,
                    Key::Char(c @ '1'..='6') => c as usize - '1' as usize,
                    Key::Enter => choice,
                    _ => return Flow::Go,
                };
                if matches!(k, Key::Enter | Key::Char('1'..='6')) {
                    let p = Priority::ALL[choice];
                    self.say(format!("Setting {name} to {}…", p.label()), false);
                    redraw(self);
                    let r = actions::set_priority(target, p);
                    self.report(r, format!("{name} now runs at {} priority.", p.label().to_lowercase()));
                } else {
                    self.overlay = Overlay::Priority { target, name, choice };
                }
                return Flow::Go;
            }
        }
        if self.typing {
            let before = self.filter.len();
            match k {
                Key::Char(c) => self.filter.push(c),
                // Backspace on an empty field closes it, as in a shell's search.
                Key::Backspace if self.filter.is_empty() => self.typing = false,
                Key::Backspace => {
                    self.filter.pop();
                }
                Key::Enter => self.typing = false,
                Key::Esc => {
                    self.filter.clear();
                    self.typing = false;
                }
                Key::Delete | Key::Ctrl('u') => self.filter.clear(),
                other => self.navigate(other),
            }
            // A changed filter starts again from the top of what it matches.
            if self.filter.len() != before {
                self.sel = 0;
                self.sel_pid = None;
                self.follow = false;
            }
            return Flow::Go;
        }
        match k {
            Key::Char('q') => return Flow::Quit,
            // Esc never quits: it's pressed by reflex to close things. It clears the filter.
            Key::Esc => self.filter.clear(),
            Key::Char('/') => self.typing = true,
            Key::Char('s') | Key::Tab => self.cycle_sort(true),
            Key::Char('S') | Key::BackTab => self.cycle_sort(false),
            Key::Char('>') => self.sort_by_place(|now, n| now.map_or(Some(0), |i| Some((i + 1) % n.max(1)))),
            Key::Char('<') => self.sort_by_place(|now, n| now.map_or(Some(0), |i| Some((i + n.max(1) - 1) % n.max(1)))),
            Key::Char(c @ '1'..='9') => self.sort_by_place(|_, _| Some(c as usize - '1' as usize)),
            Key::Char('r') => self.reverse = !self.reverse,
            Key::Char('f') => {
                self.follow = !self.follow;
                let msg = match (self.follow, self.selected()) {
                    (true, Some(r)) => format!("Following {} as the list re-sorts (f stops).", r.name),
                    _ => "The selection stays in its place in the list.".into(),
                };
                self.say(msg, false);
            }
            Key::Char('e') if self.by_app => self.expanded.extend(self.openable.iter().copied()),
            Key::Char('E') if self.by_app => self.expanded.clear(),
            Key::Char('c') => self.copy(false),
            Key::Char('C') => self.copy(true),
            Key::Char('+') | Key::Char('=') => self.change_interval(true),
            Key::Char('-') => self.change_interval(false),
            // No message for view changes: the box title already says "by app" / "paused", and a
            // message would hide the key bar for nothing.
            Key::Char('t') => self.by_app = !self.by_app,
            Key::Char(' ') => self.paused = !self.paused,
            Key::Char('?') => self.overlay = Overlay::Help,
            Key::Char('i') => self.overlay = Overlay::Details,
            Key::Enter => match self.selected() {
                Some(r) if self.by_app && r.has_children => self.toggle(r.pid),
                Some(_) => self.overlay = Overlay::Details,
                None => {}
            },
            Key::Right | Key::Left if !self.by_app => self.cycle_sort(k == Key::Right),
            Key::Right => {
                if let Some(r) = self.selected().filter(|r| r.has_children && !r.expanded) {
                    self.expanded.insert(r.pid);
                }
            }
            Key::Left => self.collapse_or_parent(),
            Key::Char('k') => self.ask_end(false),
            Key::Char('K') => self.ask_end(true),
            Key::Char('p') => self.ask_priority(),
            other => self.navigate(other),
        }
        Flow::Go
    }

    fn navigate(&mut self, k: Key) {
        let page = self.page.max(1) as isize;
        let half = (page / 2).max(1);
        let s = self.sel as isize;
        match k {
            Key::Up => self.select(s - 1),
            Key::Down => self.select(s + 1),
            Key::PageUp => self.select(s - page),
            Key::PageDown => self.select(s + page),
            Key::HalfPageUp => self.select(s - half),
            Key::HalfPageDown => self.select(s + half),
            Key::Home | Key::CtrlUp | Key::Char('g') => self.select(0),
            Key::End | Key::CtrlDown | Key::Char('G') => self.select(isize::MAX),
            _ => {}
        }
    }

    fn toggle(&mut self, pid: Pid) {
        if !self.expanded.remove(&pid) {
            self.expanded.insert(pid);
        }
    }

    /// ← closes an open row, or jumps from a process to the app it's inside.
    fn collapse_or_parent(&mut self) {
        let Some(r) = self.selected() else { return };
        if r.expanded && r.has_children {
            let pid = r.pid;
            self.expanded.remove(&pid);
        } else if r.depth > 0 {
            let depth = r.depth;
            if let Some(i) = self.rows[..self.sel].iter().rposition(|p| p.depth < depth) {
                self.select(i as isize);
            }
        }
    }

    fn ask_end(&mut self, tree: bool) {
        let Some(r) = self.selected() else { return };
        let (target, name) = ((r.pid, r.start), r.name.clone());
        let tree = tree.then(|| {
            let all: Vec<_> = self.snap.processes.iter().map(|p| (p.pid, p.parent, p.start_time)).collect();
            actions::descendants(target.0, &all)
        });
        self.overlay = Overlay::End { target, name, tree };
    }

    fn ask_priority(&mut self) {
        if !procwatch_platform::process_control().capabilities().priority {
            self.say("This system can't change process priority.", true);
            return;
        }
        let Some(r) = self.selected() else { return };
        let current = self
            .snap
            .processes
            .iter()
            .find(|p| p.pid == r.pid)
            .and_then(|p| p.base_priority)
            .and_then(Priority::from_base);
        let choice = current.and_then(|c| Priority::ALL.iter().position(|p| *p == c)).unwrap_or(2);
        self.overlay = Overlay::Priority { target: (r.pid, r.start), name: r.name.clone(), choice };
    }

    fn report(&mut self, r: Result<(), procwatch_core::actions::ActionError>, ok: String) {
        use procwatch_core::actions::ActionError;
        match r {
            Ok(()) => self.say(ok, false),
            Err(ActionError::Cancelled) => self.say("Cancelled.", false),
            Err(e) => self.say(e.to_string(), true),
        }
    }
}

/// A process on its own, as a tree node, so both views share the search and the sorting.
fn leaf(row: ProcessRow) -> TreeNode {
    let totals = Totals {
        private_bytes: row.private_bytes,
        cpu_percent: row.cpu_percent,
        power_watts: row.power_watts,
        disk_bps: row.disk_bps,
        disk_read_bps: row.disk_read_bps,
        disk_write_bps: row.disk_write_bps,
        gpu_percent: row.gpu_percent,
        gpu_dedicated: row.gpu_dedicated,
        net_bps: row.net_bps,
        net_send_bps: row.net_send_bps,
        net_recv_bps: row.net_recv_bps,
    };
    TreeNode { row, children: Vec::new(), totals }
}

/// Every row with something inside, at any depth (what expand all opens).
fn openable(nodes: &[TreeNode], out: &mut Vec<Pid>) {
    for n in nodes.iter().filter(|n| !n.children.is_empty()) {
        out.push(n.row.pid);
        openable(&n.children, out);
    }
}

fn threads(n: &TreeNode) -> Option<u32> {
    let own = n.row.threads;
    n.children.iter().fold(own, |acc, c| match (acc, threads(c)) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    })
}

fn count(n: &TreeNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn row(n: &TreeNode, depth: usize, has_children: bool, expanded: bool) -> Row {
    let t = &n.totals;
    Row {
        pid: n.row.pid,
        start: n.row.start_time,
        name: n.row.name.clone(),
        role: n.row.role.clone(),
        depth,
        has_children,
        expanded,
        count: count(n),
        cpu: t.cpu_percent,
        mem: t.private_bytes,
        disk: t.disk_bps,
        net: t.net_bps,
        power: t.power_watts,
        threads: threads(n),
        user: n.row.details.user.clone(),
        cmd: n.row.cmdline.clone(),
    }
}

fn sort_nodes(nodes: &mut [TreeNode], col: Col, reverse: bool) {
    let num = |n: &TreeNode| -> f64 {
        let t = &n.totals;
        match col {
            Col::Cpu => t.cpu_percent.unwrap_or(0.0) as f64,
            Col::Mem => t.private_bytes.unwrap_or(0) as f64,
            Col::Disk => t.disk_bps.unwrap_or(0.0),
            Col::Net => t.net_bps.unwrap_or(0.0),
            Col::Power => t.power_watts.unwrap_or(0.0) as f64,
            Col::Threads => threads(n).unwrap_or(0) as f64,
            Col::Pid => n.row.pid as f64,
            Col::Name => 0.0,
        }
    };
    nodes.sort_by(|a, b| {
        let ord = if col == Col::Name {
            a.row.name.to_lowercase().cmp(&b.row.name.to_lowercase())
        } else {
            num(a).total_cmp(&num(b))
        };
        let ord = if col.ascending() { ord } else { ord.reverse() };
        if reverse {
            ord.reverse()
        } else {
            ord
        }
    });
    for n in nodes {
        sort_nodes(&mut n.children, col, reverse);
    }
}
