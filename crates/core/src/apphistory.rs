//! App history: per-app CPU time, energy and disk use per day, collected by procwatch while it
//! runs and kept for a set number of days. One small JSON file per day in procwatch's data folder.
//! Only covers time procwatch was running (the page says so).
use crate::model::Snapshot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub cpu_seconds: f64,
    pub energy_wh: f64,
    pub read_bytes: f64,
    pub write_bytes: f64,
}

impl Usage {
    fn add(&mut self, o: &Usage) {
        self.cpu_seconds += o.cpu_seconds;
        self.energy_wh += o.energy_wh;
        self.read_bytes += o.read_bytes;
        self.write_bytes += o.write_bytes;
    }
}

/// A longer gap between snapshots is sleep or a stall, not use.
const MAX_GAP: Duration = Duration::from_secs(10);

pub struct AppHistory {
    dir: PathBuf,
    keep_days: usize,
    /// Date ("YYYY-MM-DD", local) → app name → usage.
    days: BTreeMap<String, BTreeMap<String, Usage>>,
    last: Option<Instant>,
    /// Days changed since the last save.
    dirty: std::collections::BTreeSet<String>,
}

impl AppHistory {
    /// Loads the last `keep_days` days from `dir` and deletes older files. `0` keeps every day.
    /// The newest `keep_days` files are never deleted, however old they look: a PC whose clock is
    /// wrong (years ahead after its battery died) would otherwise lose everything.
    pub fn load(dir: &Path, keep_days: usize, today: &str) -> Self {
        let mut days = BTreeMap::new();
        let oldest = oldest_kept(today, keep_days);
        let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let date = name.strip_prefix("apps-")?.strip_suffix(".json")?;
                Some((date.to_string(), e.path()))
            })
            .collect();
        files.sort_by(|a, b| b.0.cmp(&a.0)); // newest first
        for (i, (date, path)) in files.into_iter().enumerate() {
            if keep_days > 0 && date < oldest {
                if i >= keep_days {
                    let _ = std::fs::remove_file(path);
                }
                continue;
            }
            if let Some(apps) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()) {
                days.insert(date, apps);
            }
        }
        Self { dir: dir.to_path_buf(), keep_days, days, last: None, dirty: Default::default() }
    }

    /// Adds the interval since the previous snapshot to `today`. Call once per new snapshot.
    pub fn add(&mut self, snap: &Snapshot, today: &str) {
        let prev = self.last.replace(snap.taken_at);
        let Some(prev) = prev else { return };
        let dt = snap.taken_at.saturating_duration_since(prev);
        if dt.is_zero() || dt > MAX_GAP {
            return;
        }
        let secs = dt.as_secs_f64();
        let cpus = snap.system.logical_cpus.max(1) as f64;
        let day = self.days.entry(today.to_string()).or_default();
        for r in &snap.processes {
            let u = Usage {
                // cpu_percent is of the whole machine.
                cpu_seconds: r.cpu_percent.unwrap_or(0.0) as f64 / 100.0 * cpus * secs,
                energy_wh: r.power_watts.unwrap_or(0.0) as f64 * secs / 3600.0,
                read_bytes: r.disk_read_bps.unwrap_or(0.0) * secs,
                write_bytes: r.disk_write_bps.unwrap_or(0.0) * secs,
            };
            if u != Usage::default() {
                day.entry(r.name.clone()).or_default().add(&u);
            }
        }
        self.dirty.insert(today.to_string());
    }

    /// Writes changed days (atomically: a crash mid-write keeps the old file).
    pub fn save(&mut self) {
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        for date in std::mem::take(&mut self.dirty) {
            let Some(apps) = self.days.get(&date) else { continue };
            let Ok(text) = serde_json::to_string(apps) else { continue };
            let path = self.dir.join(format!("apps-{date}.json"));
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    /// Totals per app over the last `days` days up to `today`, largest energy first.
    pub fn totals(&self, today: &str, days: usize) -> Vec<(String, Usage)> {
        let kept = if self.keep_days == 0 { days } else { days.min(self.keep_days) };
        let from = oldest_kept(today, kept);
        let mut sum: BTreeMap<&str, Usage> = BTreeMap::new();
        for (_, apps) in self.days.range(from..=today.to_string()) {
            for (name, u) in apps {
                sum.entry(name).or_default().add(u);
            }
        }
        let mut v: Vec<(String, Usage)> = sum.into_iter().map(|(n, u)| (n.to_string(), u)).collect();
        v.sort_by(|a, b| b.1.energy_wh.total_cmp(&a.1.energy_wh).then(b.1.cpu_seconds.total_cmp(&a.1.cpu_seconds)));
        v
    }

    /// Days of history kept (0: forever), as set in Settings.
    pub fn keep_days(&self) -> usize {
        self.keep_days
    }

    /// Days from the first day with data up to `today`, inclusive (at least 1).
    pub fn days_kept(&self, today: &str) -> usize {
        let n = |s: &str| parse(s).map(|(y, m, d)| days_from_civil(y, m, d));
        match (self.first_day().and_then(n), n(today)) {
            (Some(a), Some(b)) => (b - a + 1).max(1) as usize,
            _ => 1,
        }
    }

    /// The earliest day with data, for "collected since".
    pub fn first_day(&self) -> Option<&str> {
        self.days.keys().next().map(String::as_str)
    }
}

/// The first date of a `days`-day window ending on `today` (both "YYYY-MM-DD").
pub fn oldest_kept(today: &str, days: usize) -> String {
    let (y, m, d) = parse(today).unwrap_or((1970, 1, 1));
    let n = days_from_civil(y, m, d) - (days.max(1) as i64 - 1);
    let (y, m, d) = civil_from_days(n);
    format!("{y:04}-{m:02}-{d:02}")
}

fn parse(s: &str) -> Option<(i64, u32, u32)> {
    let mut it = s.split('-');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

// Howard Hinnant's civil date algorithms (days since 1970-01-01).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}

/// "YYYY-MM-DD" for a day count since 1970-01-01 (for OSes without a local-date reader yet).
pub fn oldest_kept_from_epoch_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PowerSample, ProcessRow, SystemSample};

    fn snap(t: Instant, rows: &[(&str, f32, f32)]) -> Snapshot {
        Snapshot {
            taken_at: t,
            system: SystemSample { logical_cpus: 12, ..Default::default() },
            power: PowerSample::default(),
            hardware: Default::default(),
            processes: rows
                .iter()
                .map(|&(n, cpu, w)| ProcessRow {
                    name: n.into(),
                    cpu_percent: Some(cpu),
                    power_watts: Some(w),
                    ..Default::default()
                })
                .collect(),
        }
    }

    fn dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("procwatch-apphist-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    // Catches two failures: several processes of one app overwriting instead of adding up, and a
    // sleep gap being counted as an hour of CPU and energy.
    #[test]
    fn sums_instances_and_skips_sleep() {
        let mut h = AppHistory::load(&dir("sum"), 30, "2026-10-26");
        let t = Instant::now();
        h.add(&snap(t, &[]), "2026-10-26");
        // Two brave processes for 2 s: 10% of 12 CPUs each → 2.4 CPU-seconds each.
        h.add(&snap(t + Duration::from_secs(2), &[("brave.exe", 10.0, 3.6), ("brave.exe", 10.0, 3.6)]), "2026-10-26");
        // The lid was closed for an hour: not counted.
        h.add(&snap(t + Duration::from_secs(3602), &[("brave.exe", 10.0, 3.6)]), "2026-10-26");
        let v = h.totals("2026-10-26", 1);
        assert_eq!(v.len(), 1);
        assert!((v[0].1.cpu_seconds - 4.8).abs() < 1e-9, "{}", v[0].1.cpu_seconds);
        assert!((v[0].1.energy_wh - 0.004).abs() < 1e-9);
    }

    // A clock years ahead made every day look too old, and starting procwatch then deleted all of
    // them. Also catches day files piling up forever.
    #[test]
    fn a_wrong_clock_deletes_nothing_and_old_days_go() {
        let d = dir("clock");
        std::fs::create_dir_all(&d).unwrap();
        for day in 1..=10 {
            std::fs::write(d.join(format!("apps-2026-10-{day:02}.json")), "{}").unwrap();
        }
        let left = || std::fs::read_dir(&d).unwrap().count();
        AppHistory::load(&d, 10, "2031-01-01");
        assert_eq!(left(), 10, "clock years ahead");
        AppHistory::load(&d, 7, "2026-10-10");
        assert_eq!(left(), 7, "older than 7 days");
        assert!(!d.join("apps-2026-10-03.json").exists() && d.join("apps-2026-10-04.json").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    // Catches history lost on restart (file not read back).
    #[test]
    fn survives_restart() {
        let d = dir("persist");
        let mut h = AppHistory::load(&d, 30, "2026-10-26");
        let t = Instant::now();
        h.add(&snap(t, &[]), "2026-10-26");
        h.add(&snap(t + Duration::from_secs(1), &[("code.exe", 50.0, 10.0)]), "2026-10-26");
        h.save();
        let again = AppHistory::load(&d, 30, "2026-10-26");
        let v = again.totals("2026-10-26", 30);
        assert_eq!(v[0].0, "code.exe");
        assert!((v[0].1.cpu_seconds - 6.0).abs() < 1e-9);
        let _ = std::fs::remove_dir_all(&d);
    }

    // Date maths without a date library: catches off-by-one windows across month ends, year ends
    // and leap days, which would delete a day too early or keep one too long.
    #[test]
    fn date_windows_cross_months_and_years() {
        assert_eq!(oldest_kept("2026-10-26", 7), "2026-10-20");
        assert_eq!(oldest_kept("2026-03-02", 3), "2026-02-28");
        assert_eq!(oldest_kept("2024-03-01", 2), "2024-02-29");
        assert_eq!(oldest_kept("2027-01-01", 30), "2026-12-03");
        assert_eq!(oldest_kept("2026-10-26", 1), "2026-10-26");
    }
}
