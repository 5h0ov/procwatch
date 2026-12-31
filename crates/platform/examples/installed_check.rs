//! Lists installed apps, to compare with Apps & features / the registry.
fn main() {
    let t = std::time::Instant::now();
    let list = procwatch_platform::installed_source().list().expect("list apps");
    println!("{} apps in {:.0} ms", list.len(), t.elapsed().as_secs_f64() * 1000.0);
    let icon = |a: &procwatch_core::installed::InstalledApp| a.icon.as_deref().and_then(procwatch_platform::exe_icon);
    let without: Vec<_> = list.iter().filter(|a| icon(a).is_none()).collect();
    println!("{} without an icon:", without.len());
    for a in &without {
        println!("  {} {:?}", a.name, a.icon);
    }
    for a in list.iter().take(8) {
        println!(
            "  {:<40} {:<24} {:<14} {:<10} {:?}",
            a.name.chars().take(40).collect::<String>(),
            a.publisher.as_deref().unwrap_or("-").chars().take(24).collect::<String>(),
            a.version.as_deref().unwrap_or("-"),
            a.install_date.as_deref().unwrap_or("-"),
            a.size_bytes.map(|b| b / 1_048_576)
        );
    }
}
