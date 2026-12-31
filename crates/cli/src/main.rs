//! `pw`: procwatch in the terminal. It uses the same collector as the app, so every number
//! (memory, CPU, power per app) matches what the window shows. No window, no settings changes.
mod actions;
mod args;
mod format;
mod print;
mod run;
mod tui;

use args::Command;
use procwatch_core::collector::{Collector, Sources};
use procwatch_core::model::Snapshot;
use std::io::Write;
use std::sync::atomic::AtomicU64;
use std::sync::{mpsc, Arc};
use std::time::Duration;

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    // The elevated helper `or_elevate` starts (it runs this same exe) for one action.
    if raw.first().map(String::as_str) == Some(procwatch_core::elevated::FLAG) {
        std::process::exit(procwatch_platform::perform_elevated(&raw[1..]));
    }
    let opts = match args::parse(raw.into_iter()) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("pw: {msg}\n\n{}", args::HELP);
            std::process::exit(2);
        }
    };
    match opts.command {
        Command::Help => println!("{}", args::HELP),
        Command::Version => println!("pw {}", env!("CARGO_PKG_VERSION")),
        Command::End | Command::Priority | Command::Efficiency | Command::Service => {
            std::process::exit(run::action(&opts))
        }
        Command::Tui => {
            let code = tui::run(&opts);
            procwatch_platform::stop_network_usage();
            std::process::exit(code);
        }
        c if !c.needs_snapshot() => listing(&opts),
        _ => measured(&opts),
    }
}

/// The collector the app uses, with the app's learned idle draw so per-app watts split the same.
/// `interval_ms` can be changed while it runs.
pub fn spawn_collector(interval_ms: Arc<AtomicU64>, on_update: impl Fn(Arc<Snapshot>) + Send + 'static) -> Collector {
    let settings = procwatch_core::settings::load(&procwatch_core::settings::default_path());
    let cpu_idle_w = settings.cpu_idle_w;
    Collector::spawn(
        move || Sources {
            processes: procwatch_platform::process_source(),
            system: procwatch_platform::system_source(),
            power: procwatch_platform::power_source(),
            hardware: procwatch_platform::hardware_source(),
            cpu_idle_w,
        },
        interval_ms,
        Box::new(move |s| on_update(Arc::new(s.clone()))),
    )
}

/// Writes one result; false once the reader has gone (`pw -w --json | head`), so pw stops quietly
/// instead of panicking on a closed pipe.
fn emit(text: &str, clear: bool) -> bool {
    let mut out = std::io::stdout().lock();
    // Clear and redraw in place, like `top`; never in JSON, which is read by programs.
    let head: &[u8] = if clear { b"\x1b[H\x1b[2J" } else { b"" };
    out.write_all(head).and_then(|_| out.write_all(text.as_bytes())).and_then(|_| out.flush()).is_ok()
}

/// Lists that don't need a measured snapshot (services, startup apps, drivers, installed apps).
fn listing(opts: &args::Options) {
    procwatch_platform::enable_terminal_colors();
    let empty = Snapshot::empty();
    loop {
        if !emit(&print::render(opts, &empty), opts.watch && !opts.json) || !opts.watch {
            return;
        }
        std::thread::sleep(opts.every);
    }
}

/// Commands that read the collector: wait for a snapshot measured over a full interval.
fn measured(opts: &args::Options) {
    procwatch_platform::enable_terminal_colors();
    let (tx, rx) = mpsc::channel::<Arc<Snapshot>>();
    let collector = spawn_collector(Arc::new(AtomicU64::new(opts.every.as_millis() as u64)), move |s| {
        let _ = tx.send(s);
    });
    let (mut seen, mut hw_seen) = (0, 0);
    loop {
        let Ok(snap) = rx.recv_timeout(Duration::from_secs(10)) else {
            eprintln!("pw: no data from the system after 10 s");
            std::process::exit(1);
        };
        seen += 1;
        // The first snapshot measures CPU over only ~0.1 s (the collector's quick start for the
        // app). Wait for the next, measured over the full interval.
        if seen == 1 {
            continue;
        }
        // Hardware is listed in the background, and its rates (disk, network) need a second
        // reading after that; `sys` and `sensors` wait for both (a few seconds at most).
        if matches!(opts.command, Command::Sys | Command::Sensors) && seen < 10 {
            if snap.hardware.cpu.cores.is_empty() {
                continue;
            }
            hw_seen += 1;
            if hw_seen < 2 {
                continue;
            }
        }
        let ok = emit(&print::render(opts, &snap), opts.watch && !opts.json);
        if !ok || !opts.watch {
            break;
        }
    }
    collector.stop();
    // The OS would keep the network trace running after pw is gone (a later start replaces a
    // leftover one, e.g. after Ctrl+C in watch mode).
    procwatch_platform::stop_network_usage();
}
