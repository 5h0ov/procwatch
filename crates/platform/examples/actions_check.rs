//! Exercises the process actions on a throwaway process this program starts (a hidden ping),
//! reading each change back from the OS.
//! `cargo run --release -p procwatch-platform --example actions_check`
use procwatch_core::actions::Priority;
use std::os::windows::process::CommandExt;
use std::time::Duration;

fn main() {
    if let Some(pid) = std::env::args().nth(1).and_then(|a| a.parse::<u32>().ok()) {
        println!("pid {pid} has a window: {}", procwatch_platform::process_control().has_window(pid));
        return;
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = std::process::Command::new("ping")
        .args(["-n", "60", "127.0.0.1"])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .expect("start ping");
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(500));
    let c = procwatch_platform::process_control();
    let mut procs = procwatch_platform::process_source();
    let row = |procs: &mut Box<dyn procwatch_core::source::ProcessSource>| {
        procs.sample().unwrap().into_iter().find(|p| p.pid == pid).unwrap()
    };
    let start = row(&mut procs).start_time;
    println!("capabilities: {:?}", c.capabilities());
    println!("has window (hidden ping, expect false): {}", c.has_window(pid));

    for p in [Priority::BelowNormal, Priority::High, Priority::Normal] {
        let r = c.set_priority(pid, start, p);
        let base = row(&mut procs).base_priority;
        println!(
            "set priority {:<12} -> {r:?}, OS now reports {:?}",
            p.label(),
            base.and_then(Priority::from_base).map(|p| p.label())
        );
    }

    println!("efficiency mode before: {:?}", c.efficiency_mode(pid));
    println!(
        "turn on  -> {:?}, now {:?}, priority {:?}",
        c.set_efficiency_mode(pid, start, true),
        c.efficiency_mode(pid),
        row(&mut procs).base_priority.and_then(Priority::from_base).map(|p| p.label())
    );
    println!(
        "turn off -> {:?}, now {:?}, priority {:?}",
        c.set_efficiency_mode(pid, start, false),
        c.efficiency_mode(pid),
        row(&mut procs).base_priority.and_then(Priority::from_base).map(|p| p.label())
    );

    // A wrong start time (PID reused by another process) must be refused, not acted on.
    println!("wrong start time -> {:?}", c.set_priority(pid, start.map(|s| s + 1), Priority::High));

    match c.create_dump(pid, start, "ping.exe") {
        Ok(path) => {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            println!("dump -> {} ({:.1} MB)", path.display(), size as f64 / 1e6);
            let _ = std::fs::remove_file(path);
        }
        Err(e) => println!("dump -> error {e}"),
    }
    let _ = child.kill();
    // Reap it, so the killed ping doesn't linger as a zombie handle.
    let _ = child.wait();
}
