//! Lists loaded drivers with signature status, timing the checks.
fn main() {
    let t = std::time::Instant::now();
    let list = procwatch_platform::drivers();
    println!("{} drivers loaded, listed in {:.0} ms", list.len(), t.elapsed().as_secs_f64() * 1000.0);
    let t = std::time::Instant::now();
    let (mut signed, mut unsigned, mut unknown) = (0, Vec::new(), 0);
    for d in &list {
        match d.path.as_deref().and_then(procwatch_platform::driver_signed) {
            Some(true) => signed += 1,
            Some(false) => unsigned.push(d.path.as_ref().unwrap().display().to_string()),
            None => unknown += 1,
        }
    }
    println!(
        "signed {signed}, unsigned {}, unknown {unknown} ({:.0} ms)",
        unsigned.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    for u in &unsigned {
        println!("  unsigned: {u}");
    }
    for d in list.iter().take(3) {
        println!("  sample: {} -> {:?}", d.name, d.path);
    }
    if let Some(f) = std::env::args().nth(1) {
        println!("  {f}: signed = {:?}", procwatch_platform::driver_signed(std::path::Path::new(&f)));
    }
    for name in ["ntfs.sys", "tcpip.sys", "nvlddmkm.sys", "iaStorVD.sys"] {
        if let Some(d) = list.iter().find(|d| d.name.eq_ignore_ascii_case(name)) {
            println!(
                "  {:<14} {:<26} {:<16} {}",
                d.name,
                d.provider.as_deref().unwrap_or("-"),
                d.version.as_deref().unwrap_or("-").chars().take(16).collect::<String>(),
                d.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default()
            );
        }
    }
}
