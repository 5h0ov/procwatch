//! Private memory added by each data source, to find what to slim down.
fn private_mb() -> f64 {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
    unsafe {
        let _ = GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS,
            std::mem::size_of_val(&c) as u32,
        );
    }
    c.PrivateWorkingSetSize as f64 / 1048576.0
}

fn main() {
    let mut last = private_mb();
    let mut step = |name: &str| {
        let now = private_mb();
        println!("{name:<28} +{:6.1} MB  (total {now:.1})", now - last);
        last = now;
    };
    step("start");
    let mut p = procwatch_platform::process_source();
    p.sample().unwrap();
    p.sample().unwrap();
    step("process source");
    let mut s = procwatch_platform::system_source();
    s.sample().unwrap();
    let mut w = procwatch_platform::power_source();
    w.sample();
    step("system + power");
    let mut h = procwatch_platform::hardware_source();
    while h.sample().cpu.cores.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    for _ in 0..3 {
        h.sample();
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    step("hardware (all readers)");
}
