//! Moves a throwaway file to the Recycle Bin and lists drives.
fn main() {
    for v in procwatch_platform::volumes() {
        println!(
            "{} {:?} {:.1} GB free of {:.1} GB",
            v.root.display(),
            v.label,
            v.free as f64 / 1e9,
            v.total as f64 / 1e9
        );
    }
    let p = std::env::temp_dir().join("procwatch-recycle-test.txt");
    std::fs::write(&p, "procwatch recycle test").unwrap();
    println!("recycle -> {:?}, still on disk: {}", procwatch_platform::recycle(&p), p.exists());
}
