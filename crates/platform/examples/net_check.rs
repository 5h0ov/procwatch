//! Per-process network bytes, second by second, to compare with Task Manager's Network column (or a
//! download whose real rate is known, like `curl --limit-rate`). Needs an administrator terminal.
//! `cargo run --release -p procwatch-platform --example net_check [name]` (default: the busiest).
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn main() {
    if !procwatch_platform::caps().process_network {
        println!("Per-process network needs administrator rights: run this from an elevated terminal.");
        return;
    }
    let want = std::env::args().nth(1).map(|s| s.to_lowercase());
    let mut src = procwatch_platform::process_source();
    // The first sample starts the kernel trace; bytes are counted from then.
    let first = src.sample().expect("process list");
    if first.iter().all(|s| s.net_sent_bytes.is_none()) {
        println!("The network trace didn't start (another tool may hold too many trace sessions).");
        return;
    }
    // Raw events received (counted on arrival) vs what the reader reports (counted by event time,
    // settled): per second, for one process and for everything. A gap between the two columns, or
    // a total above the known rate, is the bug.
    let raw_recv =
        || procwatch_platform::network_events_by_id().iter().filter(|e| e.0 % 2 == 1).map(|e| e.1).sum::<u64>();
    println!("{:>4}  {:<24} {:>14} {:>16} {:>16}", "s", "process", "its Mbps", "all (reader)", "all (raw events)");
    let mut last: HashMap<u32, u64> = HashMap::new();
    let mut last_raw = raw_recv();
    let mut t = Instant::now();
    for sec in 1..=12 {
        std::thread::sleep(Duration::from_secs(1));
        let now = src.sample().expect("process list");
        let dt = t.elapsed().as_secs_f64();
        t = Instant::now();
        let recv: HashMap<u32, (u64, &str)> =
            now.iter().filter_map(|s| Some((s.pid, (s.net_recv_bytes?, s.name.as_str())))).collect();
        let delta = |pid: &u32, b: u64| b.saturating_sub(*last.get(pid).unwrap_or(&b));
        let all: u64 = recv.iter().map(|(pid, (b, _))| delta(pid, *b)).sum();
        let pick = recv
            .iter()
            .filter(|(_, (_, n))| want.as_ref().is_none_or(|w| n.to_lowercase().contains(w)))
            .max_by_key(|(pid, (b, _))| delta(pid, *b));
        let (name, its) = pick.map_or(("-", 0), |(pid, (b, n))| (*n, delta(pid, *b)));
        let raw = raw_recv();
        let mbps = |b: u64| b as f64 * 8.0 / 1e6 / dt;
        println!("{sec:>4}  {name:<24} {:>14.1} {:>16.1} {:>16.1}", mbps(its), mbps(all), mbps(raw - last_raw));
        last = recv.iter().map(|(pid, (b, _))| (*pid, *b)).collect();
        last_raw = raw;
    }
    procwatch_platform::stop_network_usage();
}
