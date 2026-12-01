use procwatch_core::history::SeriesStore;
use std::time::{Duration, Instant};

// An unplugged drive or reset GPU keeps its chart briefly (it may come back), then goes; catches
// a missed tick repeating the last value, and dead devices' charts piling up forever.
#[test]
fn device_that_disappears_is_kept_then_dropped() {
    let mut s = SeriesStore::new(10);
    let t0 = Instant::now();
    s.push_all([("disk0/read".to_string(), Some(1.0)), ("gpu1/busy".to_string(), Some(5.0))], t0);
    s.push_all([("disk0/read".to_string(), Some(2.0))], t0 + Duration::from_secs(30));
    let g = s.get("gpu1/busy").expect("kept while recently seen");
    assert_eq!(g.last(), Some(None), "missing tick recorded as a gap, not a repeat");
    s.push_all([("disk0/read".to_string(), Some(3.0))], t0 + Duration::from_secs(61));
    assert!(s.get("gpu1/busy").is_none(), "dropped after 60 s unseen");
    assert_eq!(s.get("disk0/read").unwrap().iter().collect::<Vec<_>>(), vec![Some(1.0), Some(2.0), Some(3.0)]);
}
