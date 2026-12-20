//! The real update path against the published release: GitHub's API (which refuses requests
//! without a User-Agent), the download redirect to GitHub's file host, and the checksum. Needs the
//! internet, so it's ignored in CI: `cargo test -p procwatch-platform --test windows_update -- --ignored`.
#![cfg(windows)]
use procwatch_core::update;
use procwatch_platform::update::{get, sha256};
use std::sync::atomic::{AtomicU64, Ordering};

#[test]
#[ignore]
fn latest_release_downloads_and_matches_its_checksum() {
    let info = get(update::LATEST_URL, 1 << 20, &AtomicU64::new(0)).expect("release info");
    let rel = update::parse_latest(&String::from_utf8_lossy(&info)).expect("readable release");
    let (inst, sums) = (rel.installer.expect("installer asset"), rel.checksums.expect("checksums asset"));
    let sums = String::from_utf8(get(&sums.url, 1 << 20, &AtomicU64::new(0)).expect("checksums")).unwrap();
    let want = update::checksum_for(&sums, &inst.name).expect("installer listed");
    let n = AtomicU64::new(0);
    let data = get(&inst.url, 200 << 20, &n).expect("installer");
    assert_eq!(n.load(Ordering::Relaxed), inst.size, "progress counts every byte");
    assert_eq!(sha256(&data), Some(want));
}
