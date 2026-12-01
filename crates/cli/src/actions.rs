//! Process and service actions for `pw end`, `pw priority`, `pw service` and `pw tui`. Each goes
//! through the platform's controls; one refused for lack of rights is retried after the OS's
//! permission prompt (`or_elevate`), as in the app.
use crate::args::ServiceOp;
use procwatch_core::actions::{ActionError, Priority};
use procwatch_core::elevated::ElevatedAction;
use procwatch_core::model::Pid;
use procwatch_platform::or_elevate;
use std::collections::HashMap;

/// A process to act on: its PID and start time, so a PID reused by a new process is refused.
pub type Target = (Pid, Option<u64>);

/// Ends `target`, and first `children` (deepest first, see `descendants`). Children that already
/// exited are skipped.
pub fn end(target: Target, children: &[Target]) -> Result<(), ActionError> {
    let ctl = procwatch_platform::process_control();
    for &(pid, start) in children {
        match or_elevate(ctl.end_checked(pid, start), ElevatedAction::EndTask(pid, start)) {
            Ok(()) | Err(ActionError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    let (pid, start) = target;
    or_elevate(ctl.end_checked(pid, start), ElevatedAction::EndTask(pid, start))
}

pub fn set_priority((pid, start): Target, p: Priority) -> Result<(), ActionError> {
    let ctl = procwatch_platform::process_control();
    or_elevate(ctl.set_priority(pid, start, p), ElevatedAction::SetPriority(pid, start, p))
}

pub fn set_efficiency((pid, start): Target, on: bool) -> Result<(), ActionError> {
    let ctl = procwatch_platform::process_control();
    or_elevate(ctl.set_efficiency_mode(pid, start, on), ElevatedAction::SetEfficiency(pid, start, on))
}

pub fn service(op: ServiceOp, name: &str) -> Result<(), ActionError> {
    let mgr = procwatch_platform::service_manager();
    let (r, ea) = match op {
        ServiceOp::Start => (mgr.start(name), ElevatedAction::ServiceStart(name.into())),
        ServiceOp::Stop => (mgr.stop(name), ElevatedAction::ServiceStop(name.into())),
        ServiceOp::Restart => (mgr.restart(name), ElevatedAction::ServiceRestart(name.into())),
    };
    or_elevate(r, ea)
}

/// Every process started by `root`, directly or not, deepest first (the order to end them in).
/// `procs` is (PID, parent, start time). A child must have started after its parent: Windows
/// reuses PIDs, so a process whose parent exited can name an unrelated newer process as parent.
pub fn descendants(root: Pid, procs: &[(Pid, Option<Pid>, Option<u64>)]) -> Vec<Target> {
    let start: HashMap<Pid, Option<u64>> = procs.iter().map(|&(p, _, s)| (p, s)).collect();
    let mut kids: HashMap<Pid, Vec<Pid>> = HashMap::new();
    for &(pid, parent, s) in procs {
        let Some(parent) = parent.filter(|&p| p != pid) else { continue };
        let after_parent = match (start.get(&parent).copied().flatten(), s) {
            (Some(ps), Some(cs)) => cs >= ps,
            _ => true,
        };
        if after_parent {
            kids.entry(parent).or_default().push(pid);
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::from([root]);
    fn walk(
        p: Pid,
        kids: &HashMap<Pid, Vec<Pid>>,
        start: &HashMap<Pid, Option<u64>>,
        seen: &mut std::collections::HashSet<Pid>,
        out: &mut Vec<Target>,
    ) {
        for &c in kids.get(&p).into_iter().flatten() {
            // A parent loop in the data must not recurse forever.
            if seen.insert(c) {
                walk(c, kids, start, seen, out);
                out.push((c, start.get(&c).copied().flatten()));
            }
        }
    }
    walk(root, &kids, &start, &mut seen, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // PID reuse: process 50 started before 10 did, so 50's "parent" 10 is a newer process that
    // got the PID of 50's real (exited) parent. Ending 10's tree must not end 50.
    #[test]
    fn reused_parent_pid_is_not_a_parent() {
        let procs = [
            (10, None, Some(2_000)),
            (20, Some(10), Some(3_000)),
            (30, Some(20), Some(4_000)),
            (50, Some(10), Some(1_000)),
        ];
        assert_eq!(descendants(10, &procs), vec![(30, Some(4_000)), (20, Some(3_000))]);
    }
}
