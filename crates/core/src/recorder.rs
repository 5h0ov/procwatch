//! The Recorder: saves what procwatch sees, tick by tick, to a file you can open later ("what
//! drained the battery overnight?").
//!
//! A recording is JSON Lines, one object per line, so a crash loses at most the last few lines
//! and a file can be read while it's still being written:
//! - first line, the header: `{"v":1,"started":<unix s>,"interval_ms":1000}`
//! - a process name the first time a PID appears (or when a PID is reused): `{"n":[pid,"name"]}`
//! - one line per tick: `{"t":<s since start>,"cpu":%, "mu":bytes,"mt":bytes,"pw":W|null,
//!   "p":[[pid, cpu ‰, private MB, power mW, read B/s, write B/s], ...]}`
//!
//! Only processes doing something (CPU, power or disk), plus the biggest memory users, are kept
//! each tick: that's what a recording is for, and it keeps an hour to about 5 MB, not hundreds.
use crate::model::Snapshot;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const EXTENSION: &str = "pwrec";
/// Always kept each tick, busy or not, so memory growth shows up.
const TOP_MEMORY: usize = 15;
const FLUSH_EVERY: Duration = Duration::from_secs(5);

#[derive(Serialize, Deserialize)]
struct Header {
    v: u32,
    started: u64,
    interval_ms: u64,
}

/// One process in one tick, as stored.
type Packed = (u32, u32, u32, u32, u64, u64);

#[derive(Serialize, Deserialize)]
struct Tick {
    t: f32,
    cpu: f32,
    mu: u64,
    mt: u64,
    pw: Option<f32>,
    p: Vec<Packed>,
}

#[derive(Serialize, Deserialize)]
struct Name {
    n: (u32, String),
}

/// A recording being written. Fed from the collector thread, so it keeps going while the window
/// is hidden.
pub struct Recorder {
    path: PathBuf,
    out: BufWriter<std::fs::File>,
    started: Instant,
    /// Stop on its own after this long (`None` = until stopped).
    limit: Option<Duration>,
    names: HashMap<u32, String>,
    last_flush: Instant,
    bytes: u64,
    ticks: u64,
}

impl Recorder {
    /// Starts a new recording in `dir`, named after the local time `stamp` ("2026-10-27 14-05-00").
    pub fn start(dir: &Path, stamp: &str, interval_ms: u64, limit: Option<Duration>) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{stamp}.{EXTENSION}"));
        let file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
        let mut r = Self {
            path,
            out: BufWriter::new(file),
            started: Instant::now(),
            limit,
            names: HashMap::new(),
            last_flush: Instant::now(),
            bytes: 0,
            ticks: 0,
        };
        let started = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        r.line(&Header { v: 1, started, interval_ms })?;
        r.out.flush()?;
        Ok(r)
    }

    fn line<T: Serialize>(&mut self, v: &T) -> std::io::Result<()> {
        let s = serde_json::to_string(v).map_err(std::io::Error::other)?;
        self.out.write_all(s.as_bytes())?;
        self.out.write_all(b"\n")?;
        self.bytes += s.len() as u64 + 1;
        Ok(())
    }

    /// Adds one tick. Returns false once the time limit is reached (the caller then calls `finish`).
    pub fn add(&mut self, snap: &Snapshot) -> std::io::Result<bool> {
        if self.limit.is_some_and(|l| self.started.elapsed() >= l) {
            return Ok(false);
        }
        let mut keep: Vec<&crate::model::ProcessRow> = snap
            .processes
            .iter()
            .filter(|r| r.pid != 0)
            .filter(|r| {
                r.cpu_percent.unwrap_or(0.0) >= 0.1
                    || r.power_watts.unwrap_or(0.0) >= 0.05
                    || r.disk_bps.unwrap_or(0.0) > 0.0
            })
            .collect();
        let mut by_mem: Vec<&crate::model::ProcessRow> = snap.processes.iter().filter(|r| r.pid != 0).collect();
        by_mem.sort_by_key(|r| std::cmp::Reverse(r.private_bytes.unwrap_or(0)));
        for r in by_mem.into_iter().take(TOP_MEMORY) {
            if !keep.iter().any(|k| k.pid == r.pid) {
                keep.push(r);
            }
        }
        let mut p = Vec::with_capacity(keep.len());
        for r in keep {
            if self.names.get(&r.pid) != Some(&r.name) {
                self.names.insert(r.pid, r.name.clone());
                self.line(&Name { n: (r.pid, r.name.clone()) })?;
            }
            p.push((
                r.pid,
                (r.cpu_percent.unwrap_or(0.0) * 10.0).round() as u32,
                (r.private_bytes.unwrap_or(0) / (1024 * 1024)) as u32,
                (r.power_watts.unwrap_or(0.0) * 1000.0).round() as u32,
                r.disk_read_bps.unwrap_or(0.0) as u64,
                r.disk_write_bps.unwrap_or(0.0) as u64,
            ));
        }
        let s = &snap.system;
        let t = self.started.elapsed().as_secs_f32();
        self.line(&Tick { t, cpu: s.cpu_busy_percent, mu: s.mem_used, mt: s.mem_total, pw: snap.power.package_w, p })?;
        self.ticks += 1;
        if self.last_flush.elapsed() >= FLUSH_EVERY {
            self.out.flush()?;
            self.last_flush = Instant::now();
        }
        Ok(true)
    }

    pub fn finish(mut self) -> std::io::Result<PathBuf> {
        self.out.flush()?;
        Ok(self.path)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
    pub fn limit(&self) -> Option<Duration> {
        self.limit
    }
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// One tick of a recording, read back.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Seconds since the recording started.
    pub t: f32,
    pub cpu_percent: f32,
    pub mem_used: u64,
    pub mem_total: u64,
    pub power_w: Option<f32>,
    pub procs: Vec<ProcSample>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcSample {
    pub pid: u32,
    pub name: String,
    pub cpu_percent: f32,
    pub private_mb: u32,
    pub power_w: f32,
    pub read_bps: u64,
    pub write_bps: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recording {
    /// Unix seconds.
    pub started: u64,
    pub interval_ms: u64,
    pub frames: Vec<Frame>,
}

/// Reads a recording. A half-written last line (a crash, or one still being written) is skipped.
pub fn load(path: &Path) -> std::io::Result<Recording> {
    let f = std::io::BufReader::new(std::fs::File::open(path)?);
    let mut lines = f.lines();
    let first = lines.next().ok_or_else(|| std::io::Error::other("empty recording"))??;
    let h: Header = serde_json::from_str(&first).map_err(|_| std::io::Error::other("not a procwatch recording"))?;
    let mut names: HashMap<u32, String> = HashMap::new();
    let mut frames = Vec::new();
    for line in lines {
        let line = line?;
        if let Ok(n) = serde_json::from_str::<Name>(&line) {
            names.insert(n.n.0, n.n.1);
        } else if let Ok(t) = serde_json::from_str::<Tick>(&line) {
            let procs =
                t.p.into_iter()
                    .map(|(pid, cpu, mb, mw, rd, wr)| ProcSample {
                        pid,
                        name: names.get(&pid).cloned().unwrap_or_else(|| format!("PID {pid}")),
                        cpu_percent: cpu as f32 / 10.0,
                        private_mb: mb,
                        power_w: mw as f32 / 1000.0,
                        read_bps: rd,
                        write_bps: wr,
                    })
                    .collect();
            frames.push(Frame { t: t.t, cpu_percent: t.cpu, mem_used: t.mu, mem_total: t.mt, power_w: t.pw, procs });
        }
    }
    Ok(Recording { started: h.started, interval_ms: h.interval_ms, frames })
}

/// One app over a span of a recording (processes with the same name added together per tick).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppSummary {
    pub name: String,
    pub avg_cpu: f32,
    pub peak_cpu: f32,
    /// Watt-hours.
    pub energy_wh: f64,
    pub peak_mb: u32,
    pub read_bytes: f64,
    pub written_bytes: f64,
}

/// Per-app totals over `frames`. Averages count every tick of the span, so an app that ran for
/// half of it averages half its busy figure, as it should.
pub fn summarise(frames: &[Frame]) -> Vec<AppSummary> {
    let mut apps: HashMap<&str, AppSummary> = HashMap::new();
    let n = frames.len().max(1) as f32;
    for (i, f) in frames.iter().enumerate() {
        // Each tick stands for the time until the next one (the last uses the previous gap).
        let dt = match (frames.get(i + 1), i.checked_sub(1).and_then(|j| frames.get(j))) {
            (Some(next), _) => (next.t - f.t) as f64,
            (None, Some(prev)) => (f.t - prev.t) as f64,
            _ => 0.0,
        }
        .clamp(0.0, 60.0);
        let mut tick: HashMap<&str, (f32, u32, f32, f64, f64)> = HashMap::new();
        for p in &f.procs {
            let e = tick.entry(p.name.as_str()).or_default();
            e.0 += p.cpu_percent;
            e.1 += p.private_mb;
            e.2 += p.power_w;
            e.3 += p.read_bps as f64;
            e.4 += p.write_bps as f64;
        }
        for (name, (cpu, mb, w, rd, wr)) in tick {
            let a = apps.entry(name).or_insert_with(|| AppSummary { name: name.to_string(), ..Default::default() });
            a.avg_cpu += cpu / n;
            a.peak_cpu = a.peak_cpu.max(cpu);
            a.energy_wh += w as f64 * dt / 3600.0;
            a.peak_mb = a.peak_mb.max(mb);
            a.read_bytes += rd * dt;
            a.written_bytes += wr * dt;
        }
    }
    apps.into_values().collect()
}

/// Writes `frames` as CSV: one row per process per tick.
pub fn export_csv(rec: &Recording, out: &Path) -> std::io::Result<()> {
    let mut w = BufWriter::new(std::fs::File::create(out)?);
    writeln!(w, "seconds,system_cpu_percent,memory_used_bytes,cpu_package_watts,pid,name,cpu_percent,private_mb,power_watts,read_bytes_per_s,write_bytes_per_s")?;
    for f in &rec.frames {
        let pw = f.power_w.map(|v| v.to_string()).unwrap_or_default();
        for p in &f.procs {
            let name = if p.name.contains([',', '"']) {
                format!("\"{}\"", p.name.replace('"', "\"\""))
            } else {
                p.name.clone()
            };
            writeln!(
                w,
                "{:.1},{:.1},{},{},{},{},{:.1},{},{:.3},{},{}",
                f.t,
                f.cpu_percent,
                f.mem_used,
                pw,
                p.pid,
                name,
                p.cpu_percent,
                p.private_mb,
                p.power_w,
                p.read_bps,
                p.write_bps
            )?;
        }
    }
    w.flush()
}

/// Recordings in `dir`, newest first: (path, size in bytes).
pub fn list(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut v: Vec<(PathBuf, u64)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == EXTENSION))
        .map(|e| (e.path(), e.metadata().map_or(0, |m| m.len())))
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessRow;

    fn proc(pid: u32, name: &str, cpu: f32) -> ProcessRow {
        ProcessRow {
            pid,
            name: name.into(),
            cpu_percent: Some(cpu),
            private_bytes: Some(10 << 20),
            power_watts: Some(1.0),
            ..Default::default()
        }
    }

    // A PID reused by a different program must not be read back under the old name, and a
    // half-written last line (crash mid-write) must not lose the whole recording.
    #[test]
    fn round_trip_with_pid_reuse_and_torn_tail() {
        let dir = std::env::temp_dir().join(format!("pwrec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut r = Recorder::start(&dir, "t", 1000, None).unwrap();
        let mut s = Snapshot::empty();
        s.processes = vec![proc(7, "old.exe", 5.0)];
        r.add(&s).unwrap();
        s.processes = vec![proc(7, "new.exe", 3.0)];
        r.add(&s).unwrap();
        let path = r.finish().unwrap();
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"t\":9,\"cpu\":").unwrap();
        let rec = load(&path).unwrap();
        assert_eq!(rec.frames.len(), 2);
        assert_eq!(rec.frames[0].procs[0].name, "old.exe");
        assert_eq!(rec.frames[1].procs[0].name, "new.exe");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
