//! Runs the CPU benchmark and a 1 GB disk test, to calibrate the reference scores.
use std::sync::atomic::{AtomicBool, AtomicU64};
fn main() {
    let (c, p) = (AtomicBool::new(false), AtomicU64::new(0));
    for _ in 0..2 {
        println!("single {:.0}", procwatch_core::bench::cpu_single(&c, &p).unwrap());
    }
    println!("multi  {:.0}", procwatch_core::bench::cpu_multi(&c, &p).unwrap());
    let dir = std::env::args().nth(1).map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let d = procwatch_core::bench::disk(&dir, 1 << 30, &c, &p, procwatch_platform::uncached_io).unwrap().unwrap();
    println!("disk {}: write {:.2} GB/s, read {:.2} GB/s", dir.display(), d.write_bps / 1e9, d.read_bps / 1e9);
}
