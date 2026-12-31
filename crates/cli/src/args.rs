//! Command-line parsing, by hand: a handful of flags doesn't need a dependency.
use procwatch_core::actions::Priority;
use std::time::Duration;

pub const HELP: &str = "\
pw - procwatch in the terminal (the same numbers as the procwatch app)

USAGE
  pw [top] [options]                  busiest apps (default)
  pw tui                              live full-screen view you can act on (also: pw -i)
  pw find <name|PID> [options]        apps matching a name or PID, with their processes
  pw sys [options]                    CPU, memory, power, GPUs, disks, network, battery
  pw sensors [options]                temperatures, power, clocks and fans
  pw connections [filter] [options]   open TCP/UDP connections and their process (also: conn)
  pw services [filter] [options]      background services (also: svc)
  pw startup [filter] [options]       apps that start when you sign in
  pw users [options]                  signed-in users and what their processes use
  pw drivers [filter] [options]       loaded drivers
  pw installed [filter] [options]     installed apps
  pw end <PID|name> [--tree] [--force]          end a process (also: kill)
  pw priority <PID> <low|below|normal|above|high|realtime>
  pw efficiency <PID> <on|off>
  pw service <start|stop|restart> <name>

OPTIONS
  -s, --sort <cpu|mem|power|disk|net>  sort order (default: cpu; net needs administrator)
  -n, --top <N>                        rows to show (default: 20)
      --flat                           every process on its own, not grouped by app
  -w, --watch [seconds]                keep refreshing (default every 1 s); Ctrl+C to stop
      --json                           machine-readable output; with --watch, one line per update
      --tree                           with `end`: its child processes too
  -f, --force                          with `end`: don't ask first
  -h, --help                           this help
  -V, --version                        pw's version

  An action refused for lack of rights asks for administrator permission and tries again.

IN pw tui (? lists every key)
  arrows, PgUp/PgDn, Home/End, Ctrl+↑/↓, g/G  move      f  follow the selected process
  /  filter   s S < > 1-9  sort   r  reverse   t  by app / all   e E  open / close all
  enter  open or details   i  details   k  end   K  end with children   p  priority
  c C  copy command line / PID   + -  update rate   space  pause   q  quit (esc doesn't)
  mouse: click, double-click, right-click, wheel; Shift+drag to select text
  Sort, view and update rate are remembered between runs.

EXAMPLES
  pw -s mem -n 10          ten apps using the most memory
  pw find code             Visual Studio Code and its processes
  pw -w 2 -s power         live view of power per app, every 2 s
  pw -w --json | jq .      a JSON object per line, every second
  pw connections 443       connections on port 443
  pw end 1234 --tree       end process 1234 and the processes it started";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Top,
    Tui,
    Find,
    Sys,
    Sensors,
    Connections,
    Services,
    Startup,
    Users,
    Drivers,
    Installed,
    End,
    Priority,
    Efficiency,
    Service,
    Help,
    Version,
}

impl Command {
    /// Commands that read the collector's snapshot (the others list or act directly, which is
    /// quicker than waiting a second for a measured snapshot).
    pub fn needs_snapshot(self) -> bool {
        matches!(
            self,
            Command::Top
                | Command::Tui
                | Command::Find
                | Command::Sys
                | Command::Sensors
                | Command::Connections
                | Command::Users
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Cpu,
    Mem,
    Power,
    Disk,
    Net,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceOp {
    Start,
    Stop,
    Restart,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub command: Command,
    /// The name, PID or filter text the command was given.
    pub query: String,
    pub sort: Sort,
    pub top: usize,
    pub flat: bool,
    pub watch: bool,
    pub every: Duration,
    pub json: bool,
    /// One compact JSON object per line (`--json --watch`), so the output can be piped.
    pub stream: bool,
    pub tree: bool,
    pub force: bool,
    pub priority: Priority,
    pub efficiency: bool,
    pub service_op: ServiceOp,
}

pub fn parse(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut o = Options {
        command: Command::Top,
        query: String::new(),
        sort: Sort::Cpu,
        top: 20,
        flat: false,
        watch: false,
        every: Duration::from_secs(1),
        json: false,
        stream: false,
        tree: false,
        force: false,
        priority: Priority::Normal,
        efficiency: true,
        service_op: ServiceOp::Start,
    };
    let mut args = args.peekable();
    let mut command_set = false;
    while let Some(a) = args.next() {
        // The first word may name a command; later words of the same spelling are arguments.
        if !command_set {
            let cmd = match a.as_str() {
                "top" => Some(Command::Top),
                "tui" => Some(Command::Tui),
                "find" => Some(Command::Find),
                "sys" => Some(Command::Sys),
                "sensors" => Some(Command::Sensors),
                "connections" | "conn" => Some(Command::Connections),
                "services" | "svc" => Some(Command::Services),
                "startup" => Some(Command::Startup),
                "users" => Some(Command::Users),
                "drivers" => Some(Command::Drivers),
                "installed" => Some(Command::Installed),
                "end" | "kill" => Some(Command::End),
                "priority" => Some(Command::Priority),
                "efficiency" => Some(Command::Efficiency),
                "service" => Some(Command::Service),
                "help" => Some(Command::Help),
                "version" => Some(Command::Version),
                _ => None,
            };
            if let Some(c) = cmd {
                o.command = c;
                command_set = true;
                command_args(&mut o, &mut args)?;
                continue;
            }
        }
        match a.as_str() {
            "-h" | "--help" => o.command = Command::Help,
            "-V" | "--version" => o.command = Command::Version,
            "-i" | "--tui" => o.command = Command::Tui,
            "-s" | "--sort" => {
                o.sort = match args.next().as_deref() {
                    Some("cpu") => Sort::Cpu,
                    Some("mem" | "memory") => Sort::Mem,
                    Some("power") => Sort::Power,
                    Some("disk") => Sort::Disk,
                    // Per-process network needs `caps().process_network` (Windows: administrator).
                    Some("net" | "network") if procwatch_platform::caps().process_network => Sort::Net,
                    Some("net" | "network") => {
                        return Err(
                            "sorting by network needs administrator rights (run pw from an elevated terminal)".into()
                        )
                    }
                    other => {
                        return Err(format!("unknown sort {:?} (cpu, mem, power, disk, net)", other.unwrap_or("")))
                    }
                }
            }
            "-n" | "--top" => {
                o.top = args.next().and_then(|n| n.parse().ok()).filter(|n| *n > 0).ok_or("--top needs a number")?
            }
            "--flat" => o.flat = true,
            "--json" => o.json = true,
            "--tree" => o.tree = true,
            "-f" | "--force" => o.force = true,
            "-w" | "--watch" => {
                o.watch = true;
                // An optional number of seconds right after it.
                if let Some(secs) = args.peek().and_then(|s| s.parse::<f32>().ok()) {
                    args.next();
                    o.every = Duration::from_secs_f32(secs.clamp(0.5, 60.0));
                }
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    o.stream = o.json && o.watch;
    Ok(o)
}

/// The words a command takes right after its name.
fn command_args(o: &mut Options, args: &mut std::iter::Peekable<impl Iterator<Item = String>>) -> Result<(), String> {
    match o.command {
        Command::Find => o.query = args.next().ok_or("find needs a name or PID")?,
        // An optional filter, as long as it isn't the next option.
        Command::Connections | Command::Services | Command::Startup | Command::Drivers | Command::Installed => {
            if let Some(q) = args.next_if(|s| !s.starts_with('-')) {
                o.query = q;
            }
        }
        Command::End => o.query = args.next().ok_or("end needs a PID or a process name")?,
        Command::Priority => {
            o.query = args.next().ok_or("priority needs a PID")?;
            let level = args.next().ok_or("priority needs a level (low, below, normal, above, high, realtime)")?;
            o.priority = parse_priority(&level)?;
        }
        Command::Efficiency => {
            o.query = args.next().ok_or("efficiency needs a PID")?;
            o.efficiency = match args.next().as_deref() {
                Some("on") => true,
                Some("off") => false,
                _ => return Err("efficiency needs `on` or `off`".into()),
            };
        }
        Command::Service => {
            o.service_op = match args.next().as_deref() {
                Some("start") => ServiceOp::Start,
                Some("stop") => ServiceOp::Stop,
                Some("restart") => ServiceOp::Restart,
                _ => return Err("service needs start, stop or restart".into()),
            };
            o.query = args.next().ok_or("service needs a service name")?;
        }
        _ => {}
    }
    Ok(())
}

fn parse_priority(s: &str) -> Result<Priority, String> {
    match s.to_ascii_lowercase().as_str() {
        "low" | "idle" => Ok(Priority::Low),
        "below" | "below-normal" => Ok(Priority::BelowNormal),
        "normal" => Ok(Priority::Normal),
        "above" | "above-normal" => Ok(Priority::AboveNormal),
        "high" => Ok(Priority::High),
        "realtime" => Ok(Priority::Realtime),
        _ => Err(format!("unknown priority {s:?} (low, below, normal, above, high, realtime)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_str(s: &str) -> Result<Options, String> {
        parse(s.split_whitespace().map(String::from))
    }

    // `-w` takes an optional number: "-w -s mem" must not swallow "-s" as the interval, and
    // "-w 2" must not leave "2" behind as an unknown argument.
    #[test]
    fn watch_interval_is_optional() {
        let o = parse_str("-w -s mem").unwrap();
        assert!(o.watch && o.sort == Sort::Mem && o.every == Duration::from_secs(1));
        let o = parse_str("-w 2 -n 5").unwrap();
        assert!(o.watch && o.every == Duration::from_secs(2) && o.top == 5);
    }

    // A listing's filter is optional: "pw services --json" must not take "--json" as the filter
    // (and list nothing), and "pw find top" searches for "top" rather than switching command.
    #[test]
    fn optional_filter_leaves_options_alone() {
        let o = parse_str("services --json").unwrap();
        assert!(o.command == Command::Services && o.query.is_empty() && o.json);
        let o = parse_str("find top").unwrap();
        assert!(o.command == Command::Find && o.query == "top");
    }
}
