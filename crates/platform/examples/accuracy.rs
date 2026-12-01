//! Checks procwatch's per-process numbers against Windows' own performance counters (the ones
//! Task Manager and perfmon read), sampled at the same two instants so the windows match exactly.
//! `cargo run --release -p procwatch-platform --example accuracy -- <seconds>`
use procwatch_core::rates::RateTracker;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::System::Performance::*;

const COUNTERS: [&str; 5] = [
    r"\Process(*)\ID Process",
    r"\Process(*)\% Processor Time",
    r"\Process(*)\Working Set - Private",
    r"\Process(*)\IO Read Bytes/sec",
    r"\Process(*)\IO Write Bytes/sec",
];

fn read(c: PDH_HCOUNTER) -> HashMap<String, f64> {
    let (mut bytes, mut count) = (0u32, 0u32);
    let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // NOCAP100
    unsafe { PdhGetFormattedCounterArrayW(c, fmt, &mut bytes, &mut count, None) };
    let mut buf = vec![0u64; bytes as usize / 8 + 1];
    let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if unsafe { PdhGetFormattedCounterArrayW(c, fmt, &mut bytes, &mut count, Some(items)) } != 0 {
        return HashMap::new();
    }
    unsafe { std::slice::from_raw_parts(items, count as usize) }
        .iter()
        .filter(|i| i.FmtValue.CStatus <= 1)
        .map(|i| (unsafe { i.szName.to_string() }.unwrap_or_default(), unsafe { i.FmtValue.Anonymous.doubleValue }))
        .collect()
}

fn main() {
    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let mut q = PDH_HQUERY::default();
    unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) };
    let counters: Vec<PDH_HCOUNTER> = COUNTERS
        .iter()
        .map(|p| {
            let w: Vec<u16> = p.encode_utf16().chain([0]).collect();
            let mut c = PDH_HCOUNTER::default();
            unsafe { PdhAddEnglishCounterW(q, PCWSTR(w.as_ptr()), 0, &mut c) };
            c
        })
        .collect();

    let mut procs = procwatch_platform::process_source();
    let mut sys = procwatch_platform::system_source();
    let cpus = sys.sample().unwrap().logical_cpus as f64;
    let mut rates = RateTracker::new();

    // Same instants for both: our sample and the PDH collect back to back.
    let s0 = procs.sample().unwrap();
    unsafe { PdhCollectQueryData(q) };
    let t0 = Instant::now();
    rates.update(&s0, t0, cpus as u32);
    std::thread::sleep(Duration::from_secs(secs));
    let s1 = procs.sample().unwrap();
    unsafe { PdhCollectQueryData(q) };
    let (rows, _) = rates.update(&s1, Instant::now(), cpus as u32);

    let v: Vec<HashMap<String, f64>> = counters.iter().map(|c| read(*c)).collect();
    // Instance name → pid, then pid → (cpu%, private, read, write).
    let mut win: HashMap<u32, (f64, f64, f64, f64)> = HashMap::new();
    for (inst, pid) in &v[0] {
        let g = |i: usize| v[i].get(inst).copied().unwrap_or(f64::NAN);
        win.insert(*pid as u32, (g(1) / cpus, g(2), g(3), g(4)));
    }

    let (mut n, mut cpu_err, mut worst_cpu, mut mem_err) = (0, 0.0f64, (0.0f64, String::new()), Vec::new());
    let mut disk_bad = Vec::new();
    for r in rows.iter().filter(|r| r.pid != 0) {
        let Some(&(wc, wm, wr, ww)) = win.get(&r.pid) else { continue };
        let (Some(pc), Some(pm)) = (r.cpu_percent, r.private_bytes) else { continue };
        n += 1;
        let d = (pc as f64 - wc).abs();
        cpu_err += d;
        if d > worst_cpu.0 {
            worst_cpu = (d, format!("{} ours {:.2}% windows {:.2}%", r.name, pc, wc));
        }
        if wm > 0.0 {
            mem_err.push(((pm as f64 - wm) / wm * 100.0).abs());
        }
        let (pr, pw) = (r.disk_read_bps.unwrap_or(0.0), r.disk_write_bps.unwrap_or(0.0));
        if (pr - wr).abs() > 1024.0 || (pw - ww).abs() > 1024.0 {
            disk_bad.push(format!("{} read ours {:.0} win {:.0} | write ours {:.0} win {:.0}", r.name, pr, wr, pw, ww));
        }
    }
    mem_err.sort_by(f64::total_cmp);
    println!("{n} processes matched over a {secs} s window ({cpus} logical CPUs)");
    println!("CPU: mean |diff| {:.3} points; worst {:.3} ({})", cpu_err / n as f64, worst_cpu.0, worst_cpu.1);
    println!(
        "Memory (private working set): median |diff| {:.2}%, worst {:.2}%",
        mem_err[mem_err.len() / 2],
        mem_err.last().unwrap()
    );
    println!("Disk: {} processes differ by more than 1 KB/s", disk_bad.len());
    for d in disk_bad.iter().take(8) {
        println!("  {d}");
    }
}
