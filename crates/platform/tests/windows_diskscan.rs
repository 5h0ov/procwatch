//! The disk-space scan against Windows-only folder kinds (it lives in core; junctions need Windows).
#![cfg(windows)]
use procwatch_core::diskscan::{scan, Progress};
use std::sync::Arc;

// A junction back to the root would loop forever (or count everything twice).
#[test]
fn junctions_are_not_followed() {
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
    let f = scan(&root, &Arc::new(Progress::default()));
    let _ = std::fs::remove_dir(&link);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(f.bytes, 3 << 19);
}
