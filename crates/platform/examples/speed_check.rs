//! Runs the internet speed test once.
use std::sync::atomic::{AtomicBool, AtomicU64};
fn main() {
    let (c, p) = (AtomicBool::new(false), AtomicU64::new(0));
    let d = procwatch_platform::speedtest::download(250_000_000, &c, &p);
    println!("download: {:?} Mbps", d.map(|v| v.map(|b| (b / 1e6).round())));
    let u = procwatch_platform::speedtest::upload(100_000_000, &c, &p);
    println!("upload:   {:?} Mbps", u.map(|v| v.map(|b| (b / 1e6).round())));
}
