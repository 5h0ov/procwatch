//! How accurate is per-process power? Loads chosen cores with busy threads in this process, then
//! compares the rise in real package power (RAPL) with what procwatch credits to this process.
//! `cargo run --release -p procwatch-platform --example power_check -- <seconds per step>`
//!
//! Run on a quiet machine: other activity changes the package power too.
use procwatch_core::power::attribute_power;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadAffinityMask};

/// Average package watts over `secs`, and what this process used and was credited.
struct Step {
    pkg_w: f64,
    /// Credited to this process by the current model (share of all cycles, idle included).
    model_w: f64,
    /// This process's CPU use in logical-CPU units (1.0 = one logical CPU fully busy).
    cpus_used: f64,
    /// Lowest half-second package reading.
    min_w: f64,
    /// Every process's cycles in the interval, for procwatch's own `attribute_power`.
    cycles: Vec<(u32, u64)>,
}

fn measure(secs: u64) -> Step {
    let mut procs = procwatch_platform::process_source();
    let mut power = procwatch_platform::power_source();
    let me = std::process::id();
    let cycles = |p: &mut Box<dyn procwatch_core::source::ProcessSource>| {
        p.sample()
            .unwrap()
            .into_iter()
            .map(|s| (s.pid, s.cpu_cycles.unwrap_or(0), s.cpu_time_100ns.unwrap_or(0)))
            .collect::<Vec<_>>()
    };
    let _ = power.sample();
    let c0 = cycles(&mut procs);
    let t0 = Instant::now();
    let (mut pkg, mut n, mut min_w) = (0.0, 0, f64::MAX);
    while t0.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(500));
        let s = power.sample();
        if let Some(w) = s.package_w {
            pkg += w as f64;
            min_w = min_w.min(w as f64);
            n += 1;
        }
    }
    let c1 = cycles(&mut procs);
    let wall = t0.elapsed().as_secs_f64();
    let delta: Vec<(u32, u64, u64)> = c1
        .iter()
        .filter_map(|&(pid, c, t)| {
            c0.iter()
                .find(|x| x.0 == pid)
                .map(|&(_, c_old, t_old)| (pid, c.saturating_sub(c_old), t.saturating_sub(t_old)))
        })
        .collect();
    let pkg_w = pkg / n.max(1) as f64;
    let cycles: Vec<(u32, u64)> = delta.iter().map(|&(p, c, _)| (p, c)).collect();
    // The model procwatch used before: the whole package split by share of all cycles, idle included.
    let all: u64 = cycles.iter().map(|c| c.1).sum();
    let old = pkg_w * cycles.iter().find(|c| c.0 == me).map_or(0, |c| c.1) as f64 / all.max(1) as f64;
    let mine = delta.iter().find(|d| d.0 == me).copied().unwrap_or((me, 0, 0));
    Step { pkg_w, model_w: old, cycles, cpus_used: mine.2 as f64 / 1e7 / wall, min_w }
}

/// Busy threads pinned one per logical CPU in `cpus`, until `stop`.
fn burn(cpus: &[usize], stop: &Arc<AtomicBool>) -> Vec<std::thread::JoinHandle<()>> {
    cpus.iter()
        .map(|&cpu| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) };
                let mut x: u64 = 1;
                while !stop.load(Ordering::Relaxed) {
                    for _ in 0..10_000 {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    }
                    std::hint::black_box(x);
                }
            })
        })
        .collect()
}

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(8);
    // The hardware reader starts in the background; its first samples are empty.
    let mut src = procwatch_platform::hardware_source();
    let mut hw = src.sample();
    for _ in 0..50 {
        if !hw.cpu.cores.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        hw = src.sample();
    }
    let classes: Vec<u8> = hw.cpu.cores.iter().map(|c| c.efficiency_class).collect();
    let top = classes.iter().copied().max().unwrap_or(0);
    let p: Vec<usize> = (0..classes.len()).filter(|&i| classes[i] == top).collect();
    let e: Vec<usize> = (0..classes.len()).filter(|&i| classes[i] != top).collect();
    println!("logical CPUs: {} (performance {:?}, efficiency {:?})", classes.len(), p, e);
    // One thread per physical P-core: on this chip P-cores have two logical CPUs each (0,1 = core 0).
    let p_phys: Vec<usize> = p.iter().copied().step_by(2).collect();

    // A/B rounds: load off, load on, repeated. Background activity on this machine lands in both
    // halves about equally, so the paired differences average it out.
    println!("\n{} rounds of {secs} s off / {secs} s on per load", ROUNDS);
    // Idle baseline: the lowest package power seen so far (calibrated first, then kept up to date).
    let mut baseline = measure(secs * 3).min_w;
    println!("idle baseline (lowest reading): {baseline:.2} W");
    println!("{:<26} {:>9} {:>14} {:>9} {:>10} {:>6}", "load", "off", "rise", "old model", "new model", "CPUs");
    let steps: Vec<(&str, Vec<usize>)> = vec![
        ("1 thread, P-core", vec![p[0]]),
        ("1 thread, E-core", vec![e[0]]),
        ("2 threads, 1 P-core (HT)", vec![p[0], p[1]]),
        ("4 threads, 4 P-cores", p_phys.clone()),
        ("4 threads, 4 E-cores", e.clone()),
        ("all logical CPUs", (0..classes.len()).collect()),
    ];
    for (name, cpus) in steps {
        let (mut offs, mut rises, mut models, mut news, mut used) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..ROUNDS {
            let off = measure(secs);
            let stop = Arc::new(AtomicBool::new(false));
            let threads = burn(&cpus, &stop);
            std::thread::sleep(Duration::from_millis(500)); // clocks ramp up
            let on = measure(secs);
            stop.store(true, Ordering::Relaxed);
            for t in threads {
                let _ = t.join();
            }
            std::thread::sleep(Duration::from_millis(500));
            baseline = baseline.min(off.min_w);
            offs.push(off.pkg_w);
            // New model: package minus the idle baseline, split by share of busy CPU time.
            let me = std::process::id();
            news.push(
                attribute_power(Some(on.pkg_w as f32), Some(baseline as f32), &on.cycles)[&me].unwrap_or(0.0) as f64
            );
            rises.push(on.pkg_w - off.pkg_w);
            models.push(on.model_w);
            used.push(on.cpus_used);
        }
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let rise = mean(&rises);
        // Standard error of the mean rise: how much the background noise leaves.
        let se = (rises.iter().map(|r| (r - rise).powi(2)).sum::<f64>() / (rises.len() - 1) as f64).sqrt()
            / (rises.len() as f64).sqrt();
        println!(
            "{:<26} {:>7.2} W {:>6.2} ± {:>4.2} W {:>7.2} W {:>8.2} W {:>6.2}",
            name,
            mean(&offs),
            rise,
            se,
            mean(&models),
            mean(&news),
            mean(&used)
        );
    }
    println!("\noff = package with no load; rise = extra package power the load caused (± noise).");
    println!("old model = what procwatch credits today (share of all cycles, idle included).");
    println!("new model = procwatch's attribute_power: (package - idle baseline) split by share of busy cycles.");
}

const ROUNDS: usize = 6;
