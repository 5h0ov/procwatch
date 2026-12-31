//! The disk-space scan against Windows-only folder kinds (it lives in core; junctions need Windows).
#![cfg(windows)]
use procwatch_core::diskscan::{scan, Progress};
use std::sync::atomic::Ordering;

// A junction back to the root would loop forever (or count everything twice). A hard link counted
// twice makes a drive add up to more than it holds.
#[test]
fn junctions_are_not_followed_and_hard_links_are_noticed() {
    let root = std::env::temp_dir().join(format!("procwatch-scan-{}-junction", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("a")).unwrap();
    std::fs::write(root.join("a/one.bin"), vec![0u8; 3 << 19]).unwrap();
    let link = root.join("a").join("loop");
    let ok = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&root)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(ok, "couldn't create a junction to test with");
    // A second name for the file: takes no more space, though both folders list it.
    std::fs::create_dir_all(root.join("b")).unwrap();
    std::fs::hard_link(root.join("a/one.bin"), root.join("b/same.bin")).unwrap();
    let progress = Progress::default();
    let f = scan(&root, &progress, procwatch_platform::disk_source());
    let _ = std::fs::remove_dir(&link);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!((f.files, f.bytes), (2, 3 << 19));
    assert_eq!(progress.repeated.load(Ordering::Relaxed), 3 << 19);
}
