//! Scans a folder (default: your user folder) and reports time, totals and memory used.
use std::sync::Arc;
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
    let f = procwatch_core::diskscan::scan(&root, &Arc::new(Default::default()));
    let after = mem(&mut procs);
    println!(
        "{}: {:.2} GB in {} files, {} folders, {} unreadable",
        root.display(),
        f.bytes as f64 / 1e9,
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
    for c in f.folders.iter().take(5) {
        println!("  {:<30} {:.2} GB", c.name, c.bytes as f64 / 1e9);
    }
}
