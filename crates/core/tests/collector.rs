use procwatch_core::collector::{Collector, Sources};
use procwatch_core::hardware::{Gpu, GpuKind, HardwareSample, ProcessGpu};
use procwatch_core::model::{PowerSample, ProcessSample, SystemSample};
use procwatch_core::source::{HardwareSource, PowerSource, ProcessSource, SystemSource};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct FakeProcs {
    tick: u64,
    fail_after: Option<u64>,
}
impl ProcessSource for FakeProcs {
    fn sample(&mut self) -> anyhow::Result<Vec<ProcessSample>> {
        self.tick += 1;
        if self.fail_after.is_some_and(|n| self.tick > n) {
            anyhow::bail!("boom");
        }
        let p = |pid, parent, name: &str, cycles| ProcessSample {
            pid,
            parent,
            name: name.into(),
            start_time: Some(1),
            cpu_time_100ns: Some(self.tick * 1000 * pid as u64),
            cpu_cycles: Some(self.tick * cycles),
            cmdline: Some(if pid == 3 { "x tsserver.js".into() } else { String::new() }),
            ..Default::default()
        };
        Ok(vec![p(1, None, "Code.exe", 100), p(2, Some(1), "Code.exe", 100), p(3, Some(1), "Code.exe", 200)])
    }
}
struct FakeSys;
impl SystemSource for FakeSys {
    fn sample(&mut self) -> anyhow::Result<SystemSample> {
        Ok(SystemSample { logical_cpus: 4, cpu_busy_percent: 10.0, mem_total: 100, mem_used: 40, ..Default::default() })
    }
}
struct FakePower;
impl PowerSource for FakePower {
    fn sample(&mut self) -> PowerSample {
        PowerSample { package_w: Some(20.0), ..Default::default() }
    }
}

fn wait_until(mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[derive(Default)]
struct FakeHw(Vec<ProcessGpu>);
impl HardwareSource for FakeHw {
    fn sample(&mut self) -> HardwareSample {
        HardwareSample { per_process_gpu: self.0.clone(), gpu_usage_read: true, ..Default::default() }
    }
}

fn sources(fail_after: Option<u64>, gpu: Vec<ProcessGpu>) -> Sources {
    Sources {
        processes: Box::new(FakeProcs { tick: 0, fail_after }),
        system: Box::new(FakeSys),
        power: Box::new(FakePower),
        hardware: Box::new(FakeHw(gpu)),
        cpu_idle_w: None,
    }
}

fn spawn(fail_after: Option<u64>, interval_ms: u64) -> (Collector, Arc<AtomicU32>) {
    spawn_with(sources(fail_after, Vec::new()), interval_ms)
}

fn spawn_with(src: Sources, interval_ms: u64) -> (Collector, Arc<AtomicU32>) {
    let updates = Arc::new(AtomicU32::new(0));
    let u = updates.clone();
    let c = Collector::spawn(
        move || src,
        Arc::new(AtomicU64::new(interval_ms)),
        Box::new(move |_| {
            u.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (c, updates)
}

// End to end through the collector thread: catches power, roles or history not reaching the
// published snapshot, and per-process watts not adding up to the package.
#[test]
fn collector_publishes_with_fakes() {
    let (c, updates) = spawn(None, 10);
    assert!(wait_until(
        || c.snapshot().processes.iter().all(|p| p.power_watts.is_some()) && c.snapshot().processes.len() == 3
    ));
    let snap = c.snapshot();
    let total: f32 = snap.processes.iter().map(|p| p.power_watts.unwrap()).sum();
    // Processes share what's above the idle baseline, so with it they add up to the package. (The
    // fake sensor is a constant 20 W, so here the baseline is all of it.)
    let idle = snap.power.idle_w.unwrap();
    assert!((total + idle - 20.0).abs() < 0.01, "{total} + {idle}");
    assert_eq!(snap.processes.iter().find(|p| p.pid == 3).unwrap().role.as_deref(), Some("TypeScript server"));
    assert!(wait_until(|| c.history().cpu.len() >= 2 && updates.load(Ordering::SeqCst) >= 2));
    assert!(c.history().cpu.len() >= 2);
    c.stop();
}

// Catches a new refresh rate only applying after the current (possibly long) wait ends.
#[test]
fn interval_change_takes_effect() {
    let interval = Arc::new(AtomicU64::new(1000));
    let updates = Arc::new(AtomicU32::new(0));
    let u = updates.clone();
    let c = Collector::spawn(
        || sources(None, Vec::new()),
        interval.clone(),
        Box::new(move |_| {
            u.fetch_add(1, Ordering::SeqCst);
        }),
    );
    interval.store(5, Ordering::SeqCst);
    assert!(wait_until(|| updates.load(Ordering::SeqCst) >= 5), "interval change ignored");
    c.stop();
}

// A failed read must keep the last good data on screen, not blank the list.
#[test]
fn source_error_keeps_last_snapshot() {
    let (c, _) = spawn(Some(3), 10);
    assert!(wait_until(|| c.snapshot().processes.len() == 3));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(c.snapshot().processes.len(), 3);
    c.stop();
}

// Catches quitting hanging until the collector's sleep runs out.
#[test]
fn stop_joins_thread() {
    let (c, _) = spawn(None, 1000);
    let t = Instant::now();
    c.stop();
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
}

// A snapshot without CPU numbers would sort meaninglessly; catches the collector publishing
// before it has primed itself with a second sample.
#[test]
fn first_published_snapshot_has_rates() {
    let (c, _) = spawn(None, 1000);
    assert!(wait_until(|| !c.snapshot().processes.is_empty()));
    assert!(c.snapshot().processes.iter().all(|p| p.cpu_percent.is_some()));
    c.stop();
}

// Summing 60% + 50% across two GPUs would show an impossible 110%; memory, unlike usage, adds up.
#[test]
fn process_gpu_uses_busiest_gpu_not_sum() {
    let g = |gpu_index, percent, dedicated| ProcessGpu {
        pid: 3,
        gpu_index,
        gpu_id: format!("g{gpu_index}"),
        percent,
        engine: "3D".into(),
        dedicated,
        shared: 1,
    };
    let (c, _) = spawn_with(sources(None, vec![g(0, 60.0, 100), g(1, 50.0, 200)]), 10);
    assert!(wait_until(|| !c.snapshot().processes.is_empty()));
    let snap = c.snapshot();
    let p = snap.processes.iter().find(|p| p.pid == 3).unwrap();
    assert_eq!(p.gpu_percent, Some(60.0));
    assert_eq!(p.gpu_memory, Some(300));
    c.stop();
}

// An integrated GPU has no memory of its own, so counting only dedicated memory showed 0 for every
// process on PCs without a graphics card. A card's borrowed main memory stays out of its figure.
#[test]
fn integrated_gpu_memory_is_the_main_memory_it_uses() {
    struct TwoGpus;
    impl HardwareSource for TwoGpus {
        fn sample(&mut self) -> HardwareSample {
            let gpu = |id: &str, kind| Gpu { id: id.into(), kind, ..Default::default() };
            let used = |pid, id: &str, dedicated, shared| ProcessGpu {
                pid,
                gpu_id: id.into(),
                dedicated,
                shared,
                ..Default::default()
            };
            HardwareSample {
                gpus: vec![gpu("igpu", GpuKind::Integrated), gpu("card", GpuKind::Discrete)],
                per_process_gpu: vec![used(2, "igpu", 0, 700), used(3, "card", 500, 40)],
                gpu_usage_read: true,
                ..Default::default()
            }
        }
    }
    let (c, _) = spawn_with(Sources { hardware: Box::new(TwoGpus), ..sources(None, Vec::new()) }, 10);
    assert!(wait_until(|| !c.snapshot().processes.is_empty()));
    let snap = c.snapshot();
    let memory = |pid| snap.processes.iter().find(|p| p.pid == pid).unwrap().gpu_memory;
    assert_eq!((memory(2), memory(3)), (Some(700), Some(500)));
    c.stop();
}

// GPUs listed but their usage counters not read this tick: processes must show "–", not 0%.
#[test]
fn unread_gpu_usage_is_dash_not_zero() {
    struct GpuNoCounters;
    impl HardwareSource for GpuNoCounters {
        fn sample(&mut self) -> HardwareSample {
            HardwareSample { gpus: vec![Default::default()], gpu_usage_read: false, ..Default::default() }
        }
    }
    let src = Sources {
        processes: Box::new(FakeProcs { tick: 0, fail_after: None }),
        system: Box::new(FakeSys),
        power: Box::new(FakePower),
        hardware: Box::new(GpuNoCounters),
        cpu_idle_w: None,
    };
    let (c, _) = spawn_with(src, 10);
    assert!(wait_until(|| !c.snapshot().processes.is_empty()));
    assert!(c.snapshot().processes.iter().all(|p| p.gpu_percent.is_none()));
    c.stop();
}
