//! Actions an elevated copy of procwatch carries out for the normal one: `procwatch --elevated
//! <action> <args…>` performs one action and exits, reporting the result through its exit code.
use crate::actions::{ActionError, Priority, ProcessControl};
use crate::model::Pid;
use crate::services::ServiceManager;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElevatedAction {
    ServiceStart(String),
    ServiceStop(String),
    ServiceRestart(String),
    EndTask(Pid, Option<u64>),
    SetPriority(Pid, Option<u64>, Priority),
    SetEfficiency(Pid, Option<u64>, bool),
    /// A startup entry on or off: the place's `StartupPlace::id`, the entry's name, on.
    StartupSet(String, String, bool),
    /// Close an IPv4 TCP connection: local and remote address.
    TcpClose(std::net::SocketAddr, std::net::SocketAddr),
    /// Open procwatch instead of Task Manager (on) or stop (off). Always points at the helper's own
    /// exe, so no path is passed in.
    ReplaceTaskManager(bool),
    /// Start the system's own task manager past the redirect (only an elevated process can).
    OpenTaskManager,
}

pub const FLAG: &str = "--elevated";

fn start_arg(s: Option<u64>) -> String {
    s.map_or_else(|| "-".into(), |v| v.to_string())
}

fn parse_start(s: &str) -> Option<Option<u64>> {
    if s == "-" {
        Some(None)
    } else {
        s.parse().ok().map(Some)
    }
}

fn priority_arg(p: Priority) -> &'static str {
    match p {
        Priority::Low => "low",
        Priority::BelowNormal => "below-normal",
        Priority::Normal => "normal",
        Priority::AboveNormal => "above-normal",
        Priority::High => "high",
        Priority::Realtime => "realtime",
    }
}

impl ElevatedAction {
    /// Command-line arguments, starting with `--elevated`.
    pub fn to_args(&self) -> Vec<String> {
        let mut v = vec![FLAG.to_string()];
        match self {
            ElevatedAction::ServiceStart(n) => v.extend(["service-start".into(), n.clone()]),
            ElevatedAction::ServiceStop(n) => v.extend(["service-stop".into(), n.clone()]),
            ElevatedAction::ServiceRestart(n) => v.extend(["service-restart".into(), n.clone()]),
            ElevatedAction::EndTask(pid, s) => v.extend(["end".into(), pid.to_string(), start_arg(*s)]),
            ElevatedAction::SetPriority(pid, s, p) => {
                v.extend(["priority".into(), pid.to_string(), start_arg(*s), priority_arg(*p).into()])
            }
            ElevatedAction::SetEfficiency(pid, s, on) => {
                v.extend(["efficiency".into(), pid.to_string(), start_arg(*s), on.to_string()])
            }
            ElevatedAction::StartupSet(place, name, on) => {
                v.extend(["startup".into(), place.clone(), name.clone(), on.to_string()])
            }
            ElevatedAction::TcpClose(l, r) => v.extend(["tcp-close".into(), l.to_string(), r.to_string()]),
            ElevatedAction::ReplaceTaskManager(on) => v.extend(["taskmgr".into(), on.to_string()]),
            ElevatedAction::OpenTaskManager => v.push("taskmgr-open".into()),
        }
        v
    }

    /// Parses the arguments after `--elevated`.
    pub fn parse(args: &[String]) -> Option<Self> {
        let a = |i: usize| args.get(i).map(String::as_str);
        let pid = || a(1)?.parse::<Pid>().ok();
        let start = || parse_start(a(2)?);
        Some(match a(0)? {
            "service-start" => ElevatedAction::ServiceStart(a(1)?.into()),
            "service-stop" => ElevatedAction::ServiceStop(a(1)?.into()),
            "service-restart" => ElevatedAction::ServiceRestart(a(1)?.into()),
            "end" => ElevatedAction::EndTask(pid()?, start()?),
            "priority" => {
                let p = Priority::ALL.into_iter().find(|p| priority_arg(*p) == a(3).unwrap_or(""))?;
                ElevatedAction::SetPriority(pid()?, start()?, p)
            }
            "efficiency" => ElevatedAction::SetEfficiency(pid()?, start()?, a(3)?.parse().ok()?),
            // The platform checks the place id when it acts: an unknown one is refused there.
            "startup" => ElevatedAction::StartupSet(a(1)?.into(), a(2)?.into(), a(3)?.parse().ok()?),
            "tcp-close" => ElevatedAction::TcpClose(a(1)?.parse().ok()?, a(2)?.parse().ok()?),
            "taskmgr" => ElevatedAction::ReplaceTaskManager(a(1)?.parse().ok()?),
            "taskmgr-open" => ElevatedAction::OpenTaskManager,
            _ => return None,
        })
    }

    pub fn perform(
        &self,
        control: &dyn ProcessControl,
        services: &dyn ServiceManager,
        startup: &dyn crate::startup::StartupManager,
        connections: &dyn crate::connections::ConnectionSource,
    ) -> Result<(), ActionError> {
        match self {
            ElevatedAction::ServiceStart(n) => services.start(n),
            ElevatedAction::ServiceStop(n) => services.stop(n),
            ElevatedAction::ServiceRestart(n) => services.restart(n),
            ElevatedAction::EndTask(pid, s) => control.end_checked(*pid, *s),
            ElevatedAction::SetPriority(pid, s, p) => control.set_priority(*pid, *s, *p),
            ElevatedAction::SetEfficiency(pid, s, on) => control.set_efficiency_mode(*pid, *s, *on),
            ElevatedAction::StartupSet(place, name, on) => startup.set_enabled(place, name, *on),
            ElevatedAction::TcpClose(l, r) => connections.close(&crate::connections::Connection {
                protocol: crate::connections::Protocol::Tcp,
                local: *l,
                remote: Some(*r),
                state: Some(crate::connections::TcpState::Established),
                pid: 0,
            }),
            // An OS setting (Windows: registry) write with no trait in core; the app's `--elevated` handler does it.
            ElevatedAction::ReplaceTaskManager(_) | ElevatedAction::OpenTaskManager => Err(ActionError::Unsupported),
        }
    }
}

/// The elevated copy's exit code for a result.
pub fn exit_code(r: &Result<(), ActionError>) -> i32 {
    match r {
        Ok(()) => 0,
        Err(ActionError::AccessDenied) => 1,
        Err(ActionError::NotFound) => 2,
        Err(ActionError::Unsupported) => 3,
        Err(_) => 4,
    }
}

/// Back from an exit code to a result the UI can explain.
pub fn from_exit_code(code: u32) -> Result<(), ActionError> {
    match code {
        0 => Ok(()),
        1 => Err(ActionError::AccessDenied),
        2 => Err(ActionError::NotFound),
        3 => Err(ActionError::Unsupported),
        _ => Err(ActionError::Other("It failed even with administrator rights.".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The elevated copy must do exactly what was clicked: same service, same process, same start
    // time (so a reused PID is refused), same setting; catches an action or field lost in transit.
    #[test]
    fn every_action_round_trips_through_the_command_line() {
        let all = [
            ElevatedAction::ServiceStart("AntiCheatExpert Service".into()),
            ElevatedAction::ServiceStop("wuauserv".into()),
            ElevatedAction::ServiceRestart("Spooler".into()),
            ElevatedAction::EndTask(1234, Some(133_000_000_000_000_000)),
            ElevatedAction::EndTask(1234, None),
            ElevatedAction::SetPriority(42, Some(7), Priority::BelowNormal),
            ElevatedAction::SetEfficiency(42, Some(7), true),
            ElevatedAction::StartupSet("machine-run32".into(), "Intel® Graphics Software".into(), false),
            ElevatedAction::TcpClose("192.0.2.33:49408".parse().unwrap(), "198.51.100.240:443".parse().unwrap()),
            ElevatedAction::ReplaceTaskManager(true),
            ElevatedAction::ReplaceTaskManager(false),
            ElevatedAction::OpenTaskManager,
        ];
        for a in all {
            let args = a.to_args();
            assert_eq!(args[0], FLAG);
            assert_eq!(ElevatedAction::parse(&args[1..]), Some(a.clone()), "{args:?}");
        }
        for p in Priority::ALL {
            let a = ElevatedAction::SetPriority(1, None, p);
            assert_eq!(ElevatedAction::parse(&a.to_args()[1..]), Some(a));
        }
    }

    // The elevated copy runs as administrator: a malformed or unknown command line must do
    // nothing rather than fall back to some default action.
    #[test]
    fn garbage_is_rejected_not_guessed() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(ElevatedAction::parse(&s(&["end", "notapid", "-"])), None);
        assert_eq!(ElevatedAction::parse(&s(&["priority", "1", "-", "turbo"])), None);
        assert_eq!(ElevatedAction::parse(&s(&["format-disk", "C:"])), None);
    }
}
