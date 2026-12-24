//! Carries out process actions: asks before anything risky, runs slow ones in the background, and
//! explains failures.
use crate::theme::Palette;
use egui::Id;
use procwatch_core::actions::{ActionError, CopyWhat, Priority, ProcessAction, ProcessControl};
use procwatch_core::model::Snapshot;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A dump being written on its own thread: (process name, result once done).
type PendingDump = (String, Arc<Mutex<Option<Result<PathBuf, ActionError>>>>);

pub struct ActionUi {
    control: Box<dyn ProcessControl>,
    /// Waiting for a yes: the actions (one per selected process, all the same kind), the
    /// processes' label, and whether any is one of the OS's own.
    confirm: Option<(Vec<ProcessAction>, String, bool)>,
    /// Ask before ending a task (Settings `confirm_end_task`; the dialog's "Don't ask again"
    /// turns it off). The app copies it in and back out each frame.
    pub ask_end: bool,
    /// The dialog's "Don't ask again" box, kept between frames while it's open.
    skip_ticked: bool,
    message: Option<String>,
    dump: Option<PendingDump>,
    /// A finished dump: offer to show it in the file manager (Windows: Explorer).
    dump_done: Option<PathBuf>,
    /// Messages from actions finished on a background thread (those that may ask for admin rights).
    late: Arc<Mutex<Option<String>>>,
    /// The process shown in the Details panel, as it was when opened (it may exit meanwhile).
    details: Option<procwatch_core::model::ProcessRow>,
}

impl ActionUi {
    pub fn new() -> Self {
        Self {
            control: procwatch_platform::process_control(),
            confirm: None,
            ask_end: true,
            skip_ticked: false,
            message: None,
            dump: None,
            dump_done: None,
            late: Default::default(),
            details: None,
        }
    }

    /// The same action for several selected processes. Ending them (or setting realtime) asks
    /// once for all; copying puts one line per process on the clipboard; the rest run for each.
    pub fn request_all(&mut self, ctx: &egui::Context, snap: &Snapshot, actions: Vec<ProcessAction>) {
        if actions.len() <= 1 {
            for a in actions {
                self.request(ctx, snap, a);
            }
            return;
        }
        let find = |pid| snap.processes.iter().find(|r| r.pid == pid);
        let pids: Vec<_> = actions.iter().filter_map(pid_of).collect();
        let critical = pids.iter().any(|&p| find(p).is_some_and(|r| procwatch_core::actions::is_critical(&r.name)));
        match &actions[0] {
            ProcessAction::Copy(..) => {
                let lines: Vec<String> = actions
                    .iter()
                    .filter_map(|a| match a {
                        ProcessAction::Copy(what, pid) => find(*pid).map(|r| copy_text(*what, r)),
                        _ => None,
                    })
                    .collect();
                ctx.copy_text(lines.join("\n"));
            }
            ProcessAction::EndTask(..) if !self.ask_end && !critical => {
                for a in actions {
                    self.request(ctx, snap, a);
                }
            }
            ProcessAction::EndTask(..)
            | ProcessAction::EndTree(..)
            | ProcessAction::SetPriority(_, _, Priority::Realtime) => {
                let names: Vec<String> =
                    pids.iter().map(|&p| find(p).map_or_else(|| format!("PID {p}"), |r| r.name.clone())).collect();
                self.confirm = Some((actions, list_names(&names), critical));
            }
            _ => {
                for a in actions {
                    self.request(ctx, snap, a);
                }
            }
        }
    }

    pub fn request(&mut self, ctx: &egui::Context, snap: &Snapshot, a: ProcessAction) {
        let find = |pid| snap.processes.iter().find(|r| r.pid == pid);
        let label = |pid| find(pid).map_or_else(|| format!("PID {pid}"), |r| format!("{} (PID {pid})", r.name));
        let critical = |pid| find(pid).is_some_and(|r| procwatch_core::actions::is_critical(&r.name));
        use procwatch_core::elevated::ElevatedAction as E;
        match &a {
            ProcessAction::Copy(what, pid) => {
                if let Some(r) = find(*pid) {
                    ctx.copy_text(copy_text(*what, r));
                }
            }
            ProcessAction::OpenFileLocation(pid) => {
                if let Some(path) = find(*pid).and_then(|r| r.exe_path.clone()) {
                    self.report(self.control.reveal(&path), "open the file location");
                }
            }
            ProcessAction::Properties(pid) => {
                if let Some(path) = find(*pid).and_then(|r| r.exe_path.clone()) {
                    self.report(self.control.properties(&path), "show properties");
                }
            }
            ProcessAction::SearchOnline(pid) => {
                if let Some(r) = find(*pid) {
                    // Task Manager searches the executable's name, in Bing.
                    let url = format!("https://www.bing.com/search?q={}", url_encode(&r.name));
                    self.report(self.control.open_url(&url), "open the browser");
                }
            }
            ProcessAction::Details(pid) => self.details = find(*pid).cloned(),
            ProcessAction::SwitchTo(pid) => self.report(self.control.switch_to(*pid), "switch to it"),
            ProcessAction::SetEfficiency(pid, start, on) => self.background(
                ctx,
                format!("change efficiency mode of {}", label(*pid)),
                E::SetEfficiency(*pid, *start, *on),
            ),
            // Realtime can starve everything else, including the mouse and keyboard: ask first.
            ProcessAction::SetPriority(pid, _, Priority::Realtime) => {
                self.confirm = Some((vec![a.clone()], label(*pid), false))
            }
            ProcessAction::SetPriority(pid, start, p) => self.background(
                ctx,
                format!("change the priority of {}", label(*pid)),
                E::SetPriority(*pid, *start, *p),
            ),
            ProcessAction::CreateDump(pid, start) => {
                if self.dump.is_none() {
                    let name = find(*pid).map_or_else(|| format!("pid{pid}"), |r| r.name.clone());
                    let slot = Arc::new(Mutex::new(None));
                    let (out, ctx, pid, start, n) = (slot.clone(), ctx.clone(), *pid, *start, name.clone());
                    // Can take a while and write gigabytes; the window stays responsive meanwhile.
                    std::thread::spawn(move || {
                        let r = procwatch_platform::process_control().create_dump(pid, start, &n);
                        *out.lock().unwrap() = Some(r);
                        ctx.request_repaint();
                    });
                    self.dump = Some((name, slot));
                }
            }
            // No question, like Task Manager: the shell comes straight back and nothing is lost.
            // Takes a few seconds (waiting for it to exit and return), so off the UI thread. The
            // shell runs with the user's own rights, so no elevated retry is needed.
            ProcessAction::Restart(pid, start) => {
                let (late, ctx, pid, start, what) = (self.late.clone(), ctx.clone(), *pid, *start, label(*pid));
                std::thread::spawn(move || {
                    if let Err(e) = procwatch_platform::process_control().restart(pid, start) {
                        *late.lock().unwrap() = Some(format!("Couldn't restart {what}. {e}"));
                    }
                    ctx.request_repaint();
                });
            }
            // Asks first unless the user ticked "Don't ask again". The OS's own core processes
            // always ask: ending one crashes or locks the PC. A whole tree always asks (many apps).
            ProcessAction::EndTask(pid, start) if !self.ask_end && !critical(*pid) => {
                self.background(ctx, format!("end {}", label(*pid)), E::EndTask(*pid, *start))
            }
            ProcessAction::EndTask(pid, _) | ProcessAction::EndTree(pid, _, _) => {
                self.confirm = Some((vec![a.clone()], label(*pid), critical(*pid)))
            }
        }
    }

    /// Runs a process change on its own thread. If it's refused for lack of rights, the OS's
    /// permission prompt appears and an elevated helper retries just this action.
    fn background(&self, ctx: &egui::Context, what: String, action: procwatch_core::elevated::ElevatedAction) {
        let (late, ctx) = (self.late.clone(), ctx.clone());
        std::thread::spawn(move || {
            let control = procwatch_platform::process_control();
            let first = action.perform(
                &*control,
                &*procwatch_platform::service_manager(),
                &*procwatch_platform::startup_manager(),
                &*procwatch_platform::connection_source(),
            );
            match crate::elevate::or_elevate(first, action) {
                Ok(()) | Err(ActionError::Cancelled) => {}
                Err(e) => *late.lock().unwrap() = Some(format!("Couldn't {what}. {e}")),
            }
            ctx.request_repaint();
        });
    }

    fn report(&mut self, r: Result<(), ActionError>, what: &str) {
        if let Err(e) = r {
            self.message = Some(format!("Couldn't {what}. {e}"));
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, p: Palette) {
        if let Some((actions, name, critical)) = self.confirm.clone() {
            let Some(first) = actions.first() else {
                self.confirm = None;
                return;
            };
            let many = actions.len() > 1;
            let n = actions.len();
            let (title, detail, yes) = match first {
                ProcessAction::EndTree(..) => (
                    if many { format!("End {n} process trees?") } else { "End process tree?".into() },
                    format!("{name} and everything they started will be closed. Unsaved work in them will be lost."),
                    "End tree",
                ),
                ProcessAction::SetPriority(..) => (
                    "Set realtime priority?".into(),
                    format!("{name} will run ahead of everything else, including the mouse and keyboard. If it gets busy, the computer can stop responding."),
                    "Set realtime",
                ),
                _ if critical => (
                    if many { format!("End {n} tasks, including a system process?") } else { "End a system process?".into() },
                    format!(
                        "{name}: {} part of {}. Ending it can crash the PC or make it stop responding until you restart.",
                        if many { "one of them is" } else { "it is" },
                        procwatch_platform::caps().os_name
                    ),
                    "End task",
                ),
                _ => (
                    if many { format!("End {n} tasks?") } else { "End task?".into() },
                    format!("{name} will be closed. Unsaved work in {} will be lost.", if many { "them" } else { "it" }),
                    "End task",
                ),
            };
            let title = title.as_str();
            // "Don't ask again" only for an ordinary end task, never for the OS's own processes.
            let can_skip = matches!(first, ProcessAction::EndTask(..)) && !critical;
            let mut skip = self.skip_ticked;
            let decided = crate::widgets::dialog::confirm(
                ctx,
                "confirm-action",
                p,
                title,
                &detail,
                yes,
                can_skip.then_some(&mut skip),
            );
            self.skip_ticked = skip;
            if let Some(go) = decided {
                self.confirm = None;
                self.skip_ticked = false;
                // Only a confirmed end task with the box ticked stops the asking; Cancel doesn't.
                if go && skip {
                    self.ask_end = false;
                }
                if go {
                    use procwatch_core::elevated::ElevatedAction as E;
                    // In messages: the process's name when there's one, its PID among several.
                    let who = |pid: &u32| if many { format!("PID {pid}") } else { name.clone() };
                    for action in &actions {
                        match action {
                            ProcessAction::EndTask(pid, start) => {
                                self.background(ctx, format!("end {}", who(pid)), E::EndTask(*pid, *start))
                            }
                            ProcessAction::SetPriority(pid, start, pr) => self.background(
                                ctx,
                                format!("change the priority of {}", who(pid)),
                                E::SetPriority(*pid, *start, *pr),
                            ),
                            // Many processes: one permission prompt each would be too many, so no retry.
                            ProcessAction::EndTree(pid, start, kids) => {
                                if let Err(e) = self.control.end_tree(*pid, *start, kids) {
                                    self.message = Some(format!("Couldn't end {}. {e}", who(pid)));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if let Some((name, slot)) = &self.dump {
            let done = slot.lock().unwrap().take();
            match done {
                None => {
                    egui::Modal::new(Id::unique("dump-progress")).show(ctx, |ui| {
                        ui.set_width(360.0);
                        crate::widgets::text::busy(ui, &format!("Writing a dump of {name}…"), p);
                    });
                }
                Some(r) => {
                    match r {
                        Ok(path) => self.dump_done = Some(path),
                        Err(e) => self.message = Some(format!("Couldn't create a dump of {name}. {e}")),
                    }
                    self.dump = None;
                }
            }
        }

        if let Some(path) = self.dump_done.clone() {
            let shown = path.display().to_string();
            if let Some(open) = crate::widgets::dialog::notice(
                ctx,
                "dump-done",
                p,
                Some("Dump file created"),
                &shown,
                Some("Open folder"),
            ) {
                if open {
                    let _ = self.control.reveal(&path);
                }
                self.dump_done = None;
            }
        }

        if let Some(row) = &self.details {
            let title = match &row.role {
                Some(role) => format!("{} · {role}", row.name),
                None => row.name.clone(),
            };
            let cmd = row.cmdline.clone();
            let closed = crate::widgets::dialog::panel(
                ctx,
                "process-details",
                p,
                &title,
                "",
                |ui| crate::widgets::process_list::process_details(ui, row, p),
                |ui| {
                    if let Some(c) = &cmd {
                        if crate::widgets::dialog::button(ui, "Copy command line", None, p).clicked() {
                            ui.ctx().copy_text(c.clone());
                        }
                    }
                    false
                },
            );
            if closed {
                self.details = None;
            }
        }

        if let Some(m) = self.late.lock().unwrap().take() {
            self.message = Some(m);
        }
        if let Some(msg) = self.message.clone() {
            if crate::widgets::dialog::notice(ctx, "action-message", p, None, &msg, None).is_some() {
                self.message = None;
            }
        }
    }
}

fn copy_text(what: CopyWhat, r: &procwatch_core::model::ProcessRow) -> String {
    match what {
        CopyWhat::Name => r.name.clone(),
        CopyWhat::Pid => r.pid.to_string(),
        CopyWhat::Path => r.exe_path.as_ref().map(|p| p.display().to_string()).unwrap_or_default(),
        CopyWhat::CommandLine => r.cmdline.clone().unwrap_or_default(),
    }
}

/// The process an action is for.
fn pid_of(a: &ProcessAction) -> Option<u32> {
    use ProcessAction::*;
    Some(match a {
        EndTask(p, _)
        | EndTree(p, _, _)
        | Restart(p, _)
        | SetPriority(p, _, _)
        | SetEfficiency(p, _, _)
        | CreateDump(p, _) => *p,
        OpenFileLocation(p) | Copy(_, p) | SwitchTo(p) | Properties(p) | SearchOnline(p) | Details(p) => *p,
    })
}

/// "Chrome, Discord and Steam", or "Chrome, Discord, Steam and 4 more".
fn list_names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        _ if names.len() <= 3 => format!("{} and {}", names[..names.len() - 1].join(", "), names[names.len() - 1]),
        _ => format!("{} and {} more", names[..3].join(", "), names.len() - 3),
    }
}

/// Percent-encodes everything but letters, digits and `-._~` (enough for a search query).
pub fn url_encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}
