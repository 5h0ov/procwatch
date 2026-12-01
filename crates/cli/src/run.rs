//! `pw end`, `pw priority`, `pw efficiency` and `pw service`: find the process, ask when it's
//! risky, act, and say what happened. Returns the exit code (0 done, 1 not done).
use crate::actions::{self, Target};
use crate::args::{Command, Options, ServiceOp};
use procwatch_core::model::ProcessSample;
use std::io::{BufRead, Write};

pub fn action(o: &Options) -> i32 {
    let r = match o.command {
        Command::End => end(o),
        Command::Priority => one(o).and_then(|(p, t)| {
            actions::set_priority(t, o.priority).map_err(|e| e.to_string())?;
            Ok(format!("{} (PID {}) now runs at {} priority.", p.name, p.pid, o.priority.label().to_lowercase()))
        }),
        Command::Efficiency => one(o).and_then(|(p, t)| {
            actions::set_efficiency(t, o.efficiency).map_err(|e| e.to_string())?;
            let state = if o.efficiency { "on" } else { "off" };
            Ok(format!("Efficiency mode {state} for {} (PID {}).", p.name, p.pid))
        }),
        Command::Service => actions::service(o.service_op, &o.query).map_err(|e| e.to_string()).map(|()| {
            let verb = match o.service_op {
                ServiceOp::Start => "Started",
                ServiceOp::Stop => "Stopped",
                ServiceOp::Restart => "Restarted",
            };
            format!("{verb} {}.", o.query)
        }),
        _ => unreachable!("not an action"),
    };
    match r {
        Ok(msg) => {
            println!("{msg}");
            0
        }
        Err(msg) => {
            eprintln!("pw: {msg}");
            1
        }
    }
}

fn processes() -> Result<Vec<ProcessSample>, String> {
    procwatch_platform::process_source().sample().map_err(|e| format!("couldn't list processes: {e}"))
}

/// The single process `o.query` names by PID.
fn one(o: &Options) -> Result<(ProcessSample, Target), String> {
    let pid: u32 = o.query.parse().map_err(|_| format!("{:?} isn't a PID", o.query))?;
    let p = processes()?.into_iter().find(|p| p.pid == pid).ok_or(format!("no process with PID {pid}"))?;
    let t = (p.pid, p.start_time);
    Ok((p, t))
}

fn end(o: &Options) -> Result<String, String> {
    let all = processes()?;
    let me = std::process::id();
    let by_pid = o.query.parse::<u32>().ok();
    let q = o.query.to_lowercase();
    let targets: Vec<&ProcessSample> = all
        .iter()
        .filter(|p| p.pid != me)
        .filter(|p| match by_pid {
            Some(pid) => p.pid == pid,
            None => {
                let n = p.name.to_lowercase();
                n == q || n.strip_suffix(".exe") == Some(q.as_str())
            }
        })
        .collect();
    if targets.is_empty() {
        return Err(match by_pid {
            Some(pid) => format!("no process with PID {pid}"),
            None => format!("no process named {:?} (`pw find {}` searches)", o.query, o.query),
        });
    }
    let critical = targets.iter().any(|p| procwatch_core::actions::is_critical(&p.name));
    // A single PID ends like `kill` does; a name can match more than meant, so it asks first.
    if !o.force && (by_pid.is_none() || o.tree || critical) {
        let pids: Vec<String> = targets.iter().map(|p| p.pid.to_string()).collect();
        let mut q = format!("End {} (PID {})", targets[0].name, pids.join(", "));
        if o.tree {
            q += " and the processes it started";
        }
        if critical {
            q += ". It's a core system process: ending it can crash or sign out the PC";
        }
        if !confirm(&format!("{q}? [y/N] ")) {
            return Err("nothing ended (--force skips this question)".into());
        }
    }
    let tree: Vec<_> = all.iter().map(|p| (p.pid, p.parent, p.start_time)).collect();
    let mut done = Vec::new();
    for p in &targets {
        let children = if o.tree { actions::descendants(p.pid, &tree) } else { Vec::new() };
        match actions::end((p.pid, p.start_time), &children) {
            Ok(()) => done.push(format!("Ended {} (PID {}).", p.name, p.pid)),
            Err(e) => {
                done.push(format!("{} (PID {}): {e}", p.name, p.pid));
                return Err(done.join("\n"));
            }
        }
    }
    Ok(done.join("\n"))
}

/// Asks on the terminal; anything but "y" (or no terminal to answer from) is no.
fn confirm(question: &str) -> bool {
    eprint!("{question}");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).is_ok() && matches!(line.trim(), "y" | "Y" | "yes")
}
