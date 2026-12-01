//! How long one collector tick takes, split by stage, with the window open and hidden (the
//! hardware readers skip display-only readings then). `cargo run --release --example tick_cost`
use procwatch_core::power::attribute_power;
use procwatch_core::rates::RateTracker;
use procwatch_core::roles::RoleCache;
use procwatch_core::source::{HardwareSource, PowerSource, ProcessSource, SystemSource};
use procwatch_core::tree::group_by_app;
use std::time::{Duration, Instant};

struct Sources {
    procs: Box<dyn ProcessSource>,
    sys: Box<dyn SystemSource>,
    pow: Box<dyn PowerSource>,
    hw: Box<dyn HardwareSource>,
}

fn main() {
    let mut s = Sources {
        procs: procwatch_platform::process_source(),
        sys: procwatch_platform::system_source(),
        pow: procwatch_platform::power_source(),
        hw: procwatch_platform::hardware_source(),
    };
    // Hardware readers start on their own thread; wait for them so both runs measure the same work.
    while s.hw.sample().cpu.cores.is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    for (label, watched) in [("window open", true), ("hidden", false)] {
        procwatch_platform::set_watched(watched);
        run(label, &mut s);
    }
}

/// 20 ticks at the app's default 1 s refresh, so readers on their own timers (temperatures, drive
/// facts) are counted as often as in the app.
fn run(label: &str, s: &mut Sources) {
    let mut rates = RateTracker::new();
    let mut roles = RoleCache::default();
    let mut t = [Duration::ZERO; 5];
    let n = 20;
    for i in 0..=n {
        let a = Instant::now();
        let samples = s.procs.sample().unwrap();
        let b = Instant::now();
        let sys = s.sys.sample().unwrap();
        let w = s.pow.sample();
        let c = Instant::now();
        let (mut rows, cycles) = rates.update(&samples, a, sys.logical_cpus);
        let watts = attribute_power(w.package_w, None, &cycles);
        for r in &mut rows {
            r.power_watts = watts.get(&r.pid).copied().flatten();
            r.role = roles.get(r.pid, r.start_time, &r.name, r.cmdline.as_deref());
        }
        let d = Instant::now();
        let tree = group_by_app(&rows);
        let e = Instant::now();
        std::hint::black_box(s.hw.sample());
        let f = Instant::now();
        if i > 0 {
            t[0] += b - a;
            t[1] += c - b;
            t[2] += d - c;
            t[3] += e - d;
            t[4] += f - e;
        }
        std::hint::black_box(tree);
        std::thread::sleep(Duration::from_secs(1).saturating_sub(a.elapsed()));
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0 / n as f64;
    println!(
        "{label}: processes {:.2} ms, system+power {:.2} ms, rates+roles {:.2} ms, tree {:.2} ms, hardware {:.2} ms",
        ms(t[0]),
        ms(t[1]),
        ms(t[2]),
        ms(t[3]),
        ms(t[4])
    );
}
