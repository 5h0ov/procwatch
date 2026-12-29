#![cfg(windows)]
use procwatch_core::hardware::GpuKind;

// Hardware check: catches one GPU of a hybrid laptop going missing, both getting the same id or
// index, or per-process GPU usage not reading.
#[test]
#[ignore = "hardware check, needs an integrated + a discrete GPU; run with --include-ignored"]
fn lists_integrated_and_discrete_gpus() {
    procwatch_platform::want_vendor_extras(true);
    let mut hw = procwatch_platform::hardware_source();
    // Readers start on a background thread; wait until they report (CPU topology always does).
    let ready = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while hw.sample().cpu.cores.is_empty() && std::time::Instant::now() < ready {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    hw.sample();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let s = hw.sample();
    for g in &s.gpus {
        eprintln!(
            "{} {} {:?} off={} memory={:?}/{:?} busy={:?} temp={:?} power={:?} core={:?} mem={:?} fan={:?}",
            g.label(),
            g.name,
            g.pci,
            g.powered_off,
            g.memory_used(),
            g.memory_total(),
            g.busy_percent,
            g.temp_c,
            g.power_w,
            g.core_mhz,
            g.mem_mhz,
            g.fan_percent
        );
    }
    eprintln!("per-process entries: {}", s.per_process_gpu.len());
    let gpus: Vec<_> = s.gpus.iter().filter(|g| g.kind != GpuKind::Npu).collect();
    assert_eq!(gpus.len(), 2);
    assert!(gpus.iter().any(|g| g.kind == GpuKind::Integrated));
    assert!(gpus.iter().any(|g| g.kind == GpuKind::Discrete));
    assert_eq!(gpus.iter().map(|g| g.index).collect::<Vec<_>>(), vec![0, 1]);
    assert_ne!(gpus[0].id, gpus[1].id);
    // Vendor readings are matched by this: without it they'd all be missing.
    assert!(gpus.iter().all(|g| g.pci.is_some()) && gpus[0].pci != gpus[1].pci);
    assert!(gpus.iter().all(|g| g.powered_off || g.kind != GpuKind::Discrete || g.power_w.is_some()));
    assert!(gpus.iter().all(|g| g.busy_percent.is_some()));
    assert!(!s.per_process_gpu.is_empty());
}
