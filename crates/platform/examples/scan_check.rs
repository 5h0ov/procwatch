//! Scans a folder (default: your user folder) and reports time, totals and memory used.
fn count(f: &procwatch_core::diskscan::Folder) -> usize {
    1 + f.folders.iter().map(count).sum::<usize>()
}
fn main() {
    let root = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::var("USERPROFILE").unwrap().into());
    let mut procs = procwatch_platform::process_source();
    let mem = |procs: &mut Box<dyn procwatch_core::source::ProcessSource>| {
        procs
            .sample()
            .unwrap()
            .into_iter()
            .find(|p| p.pid == std::process::id())
            .and_then(|p| p.private_bytes)
            .unwrap_or(0)
    };
    let before = mem(&mut procs);
    let t = std::time::Instant::now();
    let progress = Default::default();
    let f = procwatch_core::diskscan::scan(&root, &progress, procwatch_platform::disk_source());
    let after = mem(&mut procs);
    println!(
        "{}: {:.2} GB here and {:.2} GB online only in {} files, {} folders, {} unreadable",
        root.display(),
        f.bytes as f64 / 1e9,
        f.online as f64 / 1e9,
        f.files,
        count(&f),
        f.skipped
    );
    println!(
        "took {:.1} s, tree uses ~{} MB, {} folders folded in at the top",
        t.elapsed().as_secs_f64(),
        (after.saturating_sub(before)) / 1_048_576,
        f.small_folders
    );
    let repeated = progress.repeated.load(std::sync::atomic::Ordering::Relaxed);
    println!("{:.2} GB more if every hard link counted", repeated as f64 / 1e9);
    for c in f.folders.iter().take(5) {
        println!("  {:<30} {:.2} GB, online only {:.2} GB", c.name, c.bytes as f64 / 1e9, c.online as f64 / 1e9);
    }
}
