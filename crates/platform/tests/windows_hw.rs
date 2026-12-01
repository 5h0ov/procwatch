#![cfg(windows)]

// Hardware check: catches CPU topology that contradicts itself (performance cores miscounted on a
// hybrid CPU, physical cores above logical ones) and per-core clocks or sensors not reading.
#[test]
#[ignore = "hardware check, best on a hybrid (P-core + E-core) CPU; run with --include-ignored"]
fn cpu_topology_and_sensors() {
    let mut hw = procwatch_platform::hardware_source();
    // Readers start on a background thread; wait until they report (CPU topology always does).
    let ready = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while hw.sample().cpu.cores.is_empty() && std::time::Instant::now() < ready {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    hw.sample();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let s = hw.sample();
    let c = &s.cpu;
    eprintln!(
        "{} base={:?} phys={} sockets={} cache={:?} classes={:?} mhz={:?}",
        c.name,
        c.base_mhz,
        c.physical_cores,
        c.sockets,
        c.cache_kb,
        c.cores.iter().map(|x| x.efficiency_class).collect::<Vec<_>>(),
        c.cores.iter().map(|x| x.mhz).collect::<Vec<_>>()
    );
    eprintln!("sensors: {:?}", s.sensors);
    assert!(!c.name.is_empty());
    assert!(!c.cores.is_empty());
    assert!((1..=c.cores.len()).contains(&(c.physical_cores as usize)));
    if c.is_hybrid() {
        // A hybrid CPU has both kinds; all cores in one class would mean the classes were misread.
        let hi = c.cores.iter().map(|x| x.efficiency_class).max().unwrap();
        let p_threads = c.cores.iter().filter(|x| x.efficiency_class == hi).count();
        assert!(p_threads > 0 && p_threads < c.cores.len());
    }
    assert!(c.cores.iter().all(|x| x.mhz.is_some_and(|m| m > 100)));
    assert!(s.sensors.iter().any(|x| x.value.is_some()));
    if let Some(t) = c.package_temp_c {
        assert!((20.0..105.0).contains(&t), "{t}");
    }
}

// Hardware check: catches disks, network adapters or the battery silently going unread.
#[test]
#[ignore = "hardware check, needs a laptop (battery) with network; run with --include-ignored"]
fn disks_nics_battery() {
    let mut hw = procwatch_platform::hardware_source();
    // Readers start on a background thread; wait until they report (CPU topology always does).
    let ready = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while hw.sample().cpu.cores.is_empty() && std::time::Instant::now() < ready {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    hw.sample();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let s = hw.sample();
    for d in &s.disks {
        eprintln!(
            "{} {} {:?} cap={:?} r={:?} w={:?} active={:?}",
            d.id, d.name, d.media, d.capacity, d.read_bps, d.write_bps, d.active_percent
        );
    }
    for n in &s.nics {
        eprintln!(
            "{} {} link={:?} tx={:?} rx={:?} {:?} {:?}",
            n.id, n.name, n.link_bps, n.send_bps, n.recv_bps, n.ipv4, n.ipv6
        );
    }
    eprintln!("battery {:?}", s.battery);
    assert!(s.disks.iter().any(|d| d.capacity.is_some_and(|c| c > 10_000_000_000) && d.media.is_some()));
    assert!(s.nics.iter().any(|n| n.recv_bps.is_some()));
    assert!(s.battery.is_some_and(|b| b.percent.is_some()));
}
