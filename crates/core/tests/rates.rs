use procwatch_core::model::ProcessSample;
use procwatch_core::power::attribute_power;
use procwatch_core::rates::RateTracker;
use std::time::{Duration, Instant};

fn s(pid: u32, start: u64, cpu_100ns: u64, cycles: u64, io: u64) -> ProcessSample {
    ProcessSample {
        pid,
        name: format!("p{pid}"),
        start_time: Some(start),
        cpu_time_100ns: Some(cpu_100ns),
        cpu_cycles: Some(cycles),
        disk_read_bytes: Some(io),
        disk_write_bytes: Some(0),
        private_bytes: Some(10),
        ..Default::default()
    }
}

// A process that started between two updates used all its CPU in that interval. It was left
// blank, so the busy short-lived helpers some apps spawn (shells, git, node) vanished from the
// list while the CPU total stayed high: rows summed to ~65% under a 100% header.
#[test]
fn process_started_since_last_update_counts_its_cpu() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update_since(&[s(1, 1, 0, 0, 0)], t0, 12, Some(900));
    // Started at 1000, after the previous update (900): 1.2 s of CPU in 1 s on 12 CPUs = 10%.
    let (rows, cycles) = r.update_since(
        &[s(1, 1, 0, 0, 0), s(2, 1000, 12_000_000, 50, 4_000)],
        t0 + Duration::from_secs(1),
        12,
        Some(900),
    );
    let new = rows.iter().find(|x| x.pid == 2).unwrap();
    assert!((new.cpu_percent.unwrap() - 10.0).abs() < 0.01);
    assert_eq!(new.disk_bps, Some(4_000.0));
    assert!(cycles.contains(&(2, 50)));
    // One already running but unreadable before (started at 500, earlier): still no guess.
    let (rows, _) = r.update_since(&[s(3, 500, 9_000_000, 0, 0)], t0 + Duration::from_secs(2), 12, Some(900));
    assert_eq!(rows[0].cpu_percent, None);
}

// With one sample there is no interval: catches a rate guessed from nothing (often a huge spike),
// while values that need no interval (memory) are still shown.
#[test]
fn first_sample_has_no_rate() {
    let mut r = RateTracker::new();
    let (rows, cycles) = r.update(&[s(1, 1, 0, 0, 0)], Instant::now(), 12);
    assert_eq!(rows[0].cpu_percent, None);
    assert_eq!(rows[0].disk_bps, None);
    assert_eq!(rows[0].private_bytes, Some(10));
    assert!(cycles.is_empty());
}

// Catches the CPU % formula going wrong (100 ns units, dividing by logical CPUs, wall time).
#[test]
fn cpu_percent_from_deltas() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update(&[s(1, 1, 0, 0, 0)], t0, 12);
    // 0.6 s of CPU over 1 s wall on 12 logical CPUs = 5 %.
    let (rows, _) = r.update(&[s(1, 1, 6_000_000, 100, 2_000)], t0 + Duration::from_secs(1), 12);
    let cpu = rows[0].cpu_percent.unwrap();
    assert!((cpu - 5.0).abs() < 0.01, "{cpu}");
    assert!((rows[0].disk_bps.unwrap() - 2_000.0).abs() < 0.01);
}

// A new process given an old PID (different start time) must not inherit the old one's
// counters; that would give a bogus or negative rate.
#[test]
fn pid_reuse_resets() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update(&[s(1, 1, 50_000_000, 900, 0)], t0, 12);
    let (rows, cycles) = r.update(&[s(1, 2, 10, 5, 0)], t0 + Duration::from_secs(1), 12);
    assert_eq!(rows[0].cpu_percent, None);
    assert!(cycles.is_empty());
}

// Catches an unsigned subtraction wrapping into an enormous rate when a counter goes backwards.
#[test]
fn counter_backwards_is_none() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update(&[s(1, 1, 100, 100, 100)], t0, 12);
    let (rows, _) = r.update(&[s(1, 1, 50, 50, 50)], t0 + Duration::from_secs(1), 12);
    assert_eq!(rows[0].cpu_percent, None);
    assert_eq!(rows[0].disk_bps, None);
}

// Timer jitter can report more CPU time than wall time; catches values above 100% reaching the UI.
#[test]
fn cpu_clamped_to_100() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update(&[s(1, 1, 0, 0, 0)], t0, 1);
    let (rows, _) = r.update(&[s(1, 1, 30_000_000, 0, 0)], t0 + Duration::from_secs(1), 1);
    assert_eq!(rows[0].cpu_percent, Some(100.0));
}

// Catches exited processes staying in the tracker (a slow leak, and stale counters on PID reuse).
#[test]
fn gone_processes_are_forgotten() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    r.update(&[s(1, 1, 0, 0, 0)], t0, 12);
    r.update(&[], t0 + Duration::from_secs(1), 12);
    let (rows, _) = r.update(&[s(1, 1, 10, 10, 0)], t0 + Duration::from_secs(2), 12);
    assert_eq!(rows[0].cpu_percent, None);
}

// Measured on a laptop: one busy thread on an idle system added ~6 W to a ~12 W package, but
// splitting the whole package by share of *all* cycles (idle included) credited it ~2 W. Above
// the baseline, the busy process gets what it added.
#[test]
fn busy_process_gets_the_power_above_idle() {
    let w = attribute_power(Some(18.0), Some(12.0), &[(0, 1100), (1, 100)]);
    assert_eq!(w[&0], None);
    assert!((w[&1].unwrap() - 6.0).abs() < 1e-4);
}

// Catches the power above idle being split evenly or by CPU % instead of by busy cycles.
#[test]
fn active_power_split_by_busy_cycles() {
    let w = attribute_power(Some(42.0), Some(10.0), &[(0, 500), (1, 300), (2, 100)]);
    assert!((w[&1].unwrap() - 24.0).abs() < 1e-4);
    assert!((w[&2].unwrap() - 8.0).abs() < 1e-4);
}

// Without a power sensor the column must show "—", not 0 W.
#[test]
fn no_sensor_means_none() {
    let w = attribute_power(None, None, &[(1, 300)]);
    assert_eq!(w[&1], None);
}

// The baseline lags: right after the machine drops to a new low, package < baseline briefly;
// catches that giving negative watts.
#[test]
fn package_below_baseline_is_zero_not_negative() {
    let w = attribute_power(Some(9.0), Some(11.0), &[(1, 100)]);
    assert_eq!(w[&1], Some(0.0));
}

// Zero busy cycles in total: catches a divide by zero turning every share into NaN.
#[test]
fn nothing_busy_means_zero_watts() {
    let w = attribute_power(Some(20.0), Some(12.0), &[(0, 1000), (1, 0)]);
    assert_eq!(w[&1], Some(0.0));
}

// RAPL occasionally reports a near-zero sample; taken as the baseline, it would credit the whole
// package to processes. A low percentile over many readings isn't moved by one.
#[test]
fn idle_baseline_ignores_one_odd_low_reading() {
    let mut b = procwatch_core::power::IdleBaseline::new(600);
    b.push(0.3);
    for i in 0..199 {
        b.push(12.0 + (i % 7) as f32);
    }
    assert!(b.watts().unwrap() >= 12.0);
}

// Catches read and write rates mixed up, or the combined Disk column not being their sum.
#[test]
fn read_and_write_rates_separate() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    let mut a = s(1, 1, 0, 0, 0);
    a.disk_write_bytes = Some(0);
    r.update(&[a.clone()], t0, 12);
    a.disk_read_bytes = Some(4_000);
    a.disk_write_bytes = Some(1_000);
    a.page_faults = Some(50);
    let (rows, _) = r.update(&[a], t0 + Duration::from_secs(2), 12);
    assert_eq!(rows[0].disk_read_bps, Some(2_000.0));
    assert_eq!(rows[0].disk_write_bps, Some(500.0));
    assert_eq!(rows[0].disk_bps, Some(2_500.0));
}

// An adapter reconnecting resets its byte counters to zero; that must not read as a spike.
#[test]
fn device_counter_reset_gives_none() {
    use procwatch_core::rates::CounterRates;
    let mut r = CounterRates::default();
    let t0 = Instant::now();
    assert_eq!(r.rate("eth", 1_000_000, t0), None);
    assert_eq!(r.rate("eth", 3_000_000, t0 + Duration::from_secs(2)), Some(1_000_000.0));
    assert_eq!(r.rate("eth", 500, t0 + Duration::from_secs(3)), None);
    assert_eq!(r.rate("eth", 1_500, t0 + Duration::from_secs(4)), Some(1_000.0));
}

fn gpu_use(pid: u32, gpu: &str, percent: f32) -> procwatch_core::hardware::ProcessGpu {
    procwatch_core::hardware::ProcessGpu { pid, gpu_id: gpu.into(), percent, ..Default::default() }
}

// Laptop: integrated + discrete. A game on the dGPU must not get the iGPU's watts, and the
// browser on the iGPU must not get the dGPU's.
#[test]
fn gpu_power_goes_only_to_users_of_that_gpu() {
    use procwatch_core::power::{attribute_gpu_power, GpuPower};
    let gpus = [
        GpuPower { id: "igpu", power_w: Some(3.0), idle_w: Some(1.0) },
        GpuPower { id: "dgpu", power_w: Some(40.0), idle_w: Some(8.0) },
    ];
    let w = attribute_gpu_power(&gpus, &[gpu_use(1, "dgpu", 90.0), gpu_use(2, "igpu", 30.0), gpu_use(3, "igpu", 10.0)]);
    assert!((w[&1] - 32.0).abs() < 1e-4);
    assert!((w[&2] - 1.5).abs() < 1e-4);
    assert!((w[&3] - 0.5).abs() < 1e-4);
}

// AMD/Intel Arc with no vendor library: usage is known, power isn't; catches processes being
// credited 0 W (or a made-up share) instead of nothing.
#[test]
fn gpu_without_power_reading_credits_nothing() {
    use procwatch_core::power::{attribute_gpu_power, GpuPower};
    let w = attribute_gpu_power(&[GpuPower { id: "g", power_w: None, idle_w: None }], &[gpu_use(1, "g", 50.0)]);
    assert!(w.is_empty());
}

fn snap_at(t: Instant, package_w: f32, rows: &[(&str, f32)]) -> procwatch_core::model::Snapshot {
    procwatch_core::model::Snapshot {
        taken_at: t,
        system: Default::default(),
        power: procwatch_core::model::PowerSample { package_w: Some(package_w), ..Default::default() },
        hardware: Default::default(),
        processes: rows
            .iter()
            .map(|&(name, w)| procwatch_core::model::ProcessRow {
                name: name.into(),
                power_watts: Some(w),
                ..Default::default()
            })
            .collect(),
    }
}

// Laptop lid closed for an hour between two readings: that hour mustn't count as an hour at the
// last reading's watts.
#[test]
fn energy_skips_sleep_gaps() {
    let mut e = procwatch_core::power::EnergyLedger::default();
    let t0 = Instant::now();
    e.add(&snap_at(t0, 36.0, &[("game", 36.0)]));
    e.add(&snap_at(t0 + Duration::from_secs(1), 36.0, &[("game", 36.0)]));
    e.add(&snap_at(t0 + Duration::from_secs(3601), 36.0, &[("game", 36.0)]));
    assert!((e.by_app["game"] - 0.01).abs() < 1e-9, "{}", e.by_app["game"]);
    assert!((e.total_wh - 0.01).abs() < 1e-9);
}

// Catches an app's processes overwriting each other's energy instead of adding up.
#[test]
fn processes_of_one_app_add_up() {
    let mut e = procwatch_core::power::EnergyLedger::default();
    let t0 = Instant::now();
    e.add(&snap_at(t0, 10.0, &[]));
    e.add(&snap_at(t0 + Duration::from_secs(9), 10.0, &[("brave", 2.0), ("brave", 3.0)]));
    assert!((e.by_app["brave"] - 0.0125).abs() < 1e-9);
}

// RAPL's package already includes the iGPU; catches its watts being added a second time.
#[test]
fn total_counts_integrated_gpu_once() {
    use procwatch_core::hardware::{Gpu, GpuKind};
    let pow = procwatch_core::model::PowerSample {
        package_w: Some(20.0),
        igpu_w: Some(2.0),
        idle_w: Some(8.0),
        ..Default::default()
    };
    let gpus = vec![
        Gpu { kind: GpuKind::Integrated, power_w: Some(2.0), idle_power_w: Some(0.5), ..Default::default() },
        Gpu { kind: GpuKind::Discrete, power_w: Some(30.0), idle_power_w: Some(5.0), ..Default::default() },
    ];
    let (total, idle) = procwatch_core::power::system_totals(&pow, &gpus);
    assert_eq!(total, Some(50.0));
    assert_eq!(idle, Some(13.5));
}

// Startup is busy (readings ~25 W) but last run learned 11 W. A single saved reading would fall
// below the 2nd percentile within seconds and be ignored; it must hold for the whole window.
#[test]
fn saved_idle_baseline_holds_until_readings_replace_it() {
    let mut b = procwatch_core::power::IdleBaseline::seeded(600, Some(11.0));
    for _ in 0..500 {
        b.push(25.0);
    }
    assert_eq!(b.watts(), Some(11.0));
    // A full window of new readings later, it has rolled out.
    for _ in 0..600 {
        b.push(14.0);
    }
    assert_eq!(b.watts(), Some(14.0));
}

// Network bytes are counted by PID, not by process: a process that ends and hands its PID to a
// new one within one interval leaves its bytes on the PID. Measuring the new process from zero
// (as CPU and disk are) would show the old process's whole traffic as a one-second spike.
#[test]
fn new_process_on_reused_pid_gets_no_network_spike() {
    let mut r = RateTracker::new();
    let t0 = Instant::now();
    let net = |pid, start, sent, recv| ProcessSample {
        net_sent_bytes: Some(sent),
        net_recv_bytes: Some(recv),
        ..s(pid, start, 0, 0, 0)
    };
    r.update_since(&[net(7, 1, 900_000_000, 0)], t0, 12, Some(900));
    let (rows, _) = r.update_since(&[net(7, 1000, 900_000_100, 50)], t0 + Duration::from_secs(1), 12, Some(900));
    assert_eq!(rows[0].net_bps, None);
    let (rows, _) = r.update_since(&[net(7, 1000, 900_000_300, 150)], t0 + Duration::from_secs(2), 12, Some(1900));
    assert_eq!((rows[0].net_send_bps, rows[0].net_recv_bps, rows[0].net_bps), (Some(200.0), Some(100.0), Some(300.0)));
}
