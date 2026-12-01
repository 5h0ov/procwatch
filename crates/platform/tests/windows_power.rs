#![cfg(windows)]
use procwatch_platform::power_source;
use std::time::Duration;

// Most machines lack some power interface (no RAPL meter, no battery, no admin); catches a
// missing one panicking instead of leaving the reading empty.
#[test]
fn power_sample_never_panics() {
    let mut p = power_source();
    for _ in 0..3 {
        let _ = p.sample();
    }
}

// Hardware check: catches a wrong energy unit or counter wrap giving absurd package watts.
#[test]
#[ignore = "needs a CPU with a readable RAPL energy meter; run with --include-ignored"]
fn package_power_plausible() {
    let mut p = power_source();
    p.sample();
    std::thread::sleep(Duration::from_secs(1));
    let s = p.sample();
    let w = s.package_w.expect("package power readable");
    assert!((1.0..=150.0).contains(&w), "{w}");
}
