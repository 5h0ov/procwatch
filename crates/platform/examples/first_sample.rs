//! How long each data source takes to set up and give its first reading, the way the collector
//! starts them (what decides how long a fresh procwatch shows "reading the system").
//! `cargo run --release -p procwatch-platform --example first_sample`
use std::time::Instant;

fn main() {
    let t = Instant::now();
    let mut s = procwatch_platform::system_source();
    let made = t.elapsed();
    let _ = s.sample();
    println!("system source:  made {made:?}, first sample {:?}", t.elapsed() - made);

    let t = Instant::now();
    let mut pw = procwatch_platform::power_source();
    let made = t.elapsed();
    let _ = pw.sample();
    println!("power source:   made {made:?}, first sample {:?}", t.elapsed() - made);

    let t = Instant::now();
    let mut p = procwatch_platform::process_source();
    let made = t.elapsed();
    let n = p.sample().map(|v| v.len()).unwrap_or(0);
    println!("process source: made {made:?}, first sample {:?} ({n} processes)", t.elapsed() - made);
    let t = Instant::now();
    let _ = p.sample();
    println!("process source: second sample {:?}", t.elapsed());

    let t = Instant::now();
    let _ = procwatch_platform::caps();
    println!("caps():         {:?}", t.elapsed());
}
