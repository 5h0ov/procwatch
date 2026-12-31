//! How numbers are written. Missing values are always "–", never a made-up number.

pub const DASH: &str = "–";
const MIB: f64 = 1024.0 * 1024.0;

/// Sizes in the unit that fits: B, KB, MB, then GB from 100 GB (binary units, labelled like
/// Task Manager does, or as KiB/MiB/GiB). MB keeps thousands separators so process memory lines up.
pub fn bytes(b: Option<u64>, binary_names: bool) -> String {
    let Some(b) = b else { return DASH.into() };
    let (k, m, g) = if binary_names { ("KiB", "MiB", "GiB") } else { ("KB", "MB", "GB") };
    let v = b as f64;
    if v < 1024.0 {
        format!("{b} B")
    } else if v < MIB {
        format!("{:.0} {k}", v / 1024.0)
    } else if v < 100.0 * MIB {
        format!("{:.1} {m}", v / MIB)
    } else if v < 100.0 * 1024.0 * MIB {
        format!("{} {m}", thousands((v / MIB).round() as u64))
    } else {
        format!("{:.0} {g}", v / (1024.0 * MIB))
    }
}

/// Totals (installed memory, GPU memory, folders): GB, MB or KB, whichever fits.
pub fn gigabytes(b: u64) -> String {
    let v = b as f64;
    if b > 0 && v < MIB {
        format!("{} KB", b.div_ceil(1024))
    } else if v < 1024.0 * MIB {
        format!("{:.0} MB", v / MIB)
    } else {
        format!("{:.1} GB", v / (1024.0 * MIB))
    }
}

pub fn percent(v: Option<f32>) -> String {
    v.map_or_else(|| DASH.into(), |v| format!("{v:.1}%"))
}

pub fn watts(v: Option<f32>) -> String {
    v.map_or_else(|| DASH.into(), |v| format!("{v:.1} W"))
}

/// Disk rates in the unit that fits: B/s, KB/s, MB/s, GB/s.
pub fn rate(bps: Option<f64>) -> String {
    let Some(b) = bps else { return DASH.into() };
    if b < 1.0 {
        "0 B/s".into()
    } else if b < 1024.0 {
        format!("{b:.0} B/s")
    } else if b < MIB {
        format!("{:.0} KB/s", b / 1024.0)
    } else if b < 1024.0 * MIB {
        format!("{:.1} MB/s", b / MIB)
    } else {
        format!("{:.2} GB/s", b / (1024.0 * MIB))
    }
}

/// Total CPU time (100 ns units) as h:mm:ss, like Task Manager's "CPU time" column.
pub fn cpu_time(t: Option<u64>) -> String {
    let Some(t) = t else { return DASH.into() };
    let secs = t / 10_000_000;
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

pub fn flag(v: Option<bool>) -> String {
    match v {
        Some(true) => "Yes".into(),
        Some(false) => "No".into(),
        None => DASH.into(),
    }
}

pub fn ago(d: Option<std::time::Duration>) -> String {
    let Some(d) = d else { return DASH.into() };
    let s = d.as_secs();
    match s {
        0..60 => format!("{s} s ago"),
        60..3600 => format!("{} min ago", s / 60),
        3600..86400 => format!("{} h {:02} min ago", s / 3600, s / 60 % 60),
        _ => format!("{} d {} h ago", s / 86400, s / 3600 % 24),
    }
}

pub fn count(v: Option<u64>) -> String {
    v.map_or_else(|| DASH.into(), thousands)
}

pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Unit choices from Settings, set each frame by the app (`set_units`) so every number on every
/// page follows them without passing settings around.
static FAHRENHEIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static NETWORK_BYTES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_units(u: &procwatch_core::settings::Units) {
    FAHRENHEIT.store(u.fahrenheit, std::sync::atomic::Ordering::Relaxed);
    NETWORK_BYTES.store(u.network_bytes, std::sync::atomic::Ordering::Relaxed);
}

/// A temperature (given in °C) in the chosen unit.
pub fn celsius(v: Option<f32>) -> String {
    match v {
        None => DASH.into(),
        Some(c) if FAHRENHEIT.load(std::sync::atomic::Ordering::Relaxed) => format!("{:.0} °F", c * 9.0 / 5.0 + 32.0),
        Some(c) => format!("{c:.0} °C"),
    }
}

pub fn mhz(v: Option<u32>) -> String {
    match v {
        Some(m) if m >= 1000 => format!("{:.2} GHz", m as f32 / 1000.0),
        Some(m) => format!("{m} MHz"),
        None => DASH.into(),
    }
}

/// Network rates in bits per second, as network speeds are usually quoted.
pub fn bits(bps_bytes: Option<f64>) -> String {
    if NETWORK_BYTES.load(std::sync::atomic::Ordering::Relaxed) {
        return rate(bps_bytes);
    }
    let Some(b) = bps_bytes else { return DASH.into() };
    let bits = b * 8.0;
    if bits >= 1e9 {
        format!("{:.1} Gbps", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mbps", bits / 1e6)
    } else {
        if bits >= 1e3 {
            format!("{:.0} Kbps", bits / 1e3)
        } else {
            format!("{bits:.0} bps")
        }
    }
}

/// Disk sizes as Task Manager and Explorer show them: 1024-based, so a "512 GB" drive reads 477 GB.
pub fn disk_size(b: Option<u64>) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    match b {
        Some(b) if b as f64 >= 1024.0 * GIB => format!("{:.1} TB", b as f64 / (1024.0 * GIB)),
        Some(b) => format!("{:.0} GB", b as f64 / GIB),
        None => DASH.into(),
    }
}

/// An amount of data in the unit that fits: B, KB, MB or GB.
pub fn amount(b: u64) -> String {
    let v = b as f64;
    if v < 1024.0 {
        format!("{b} B")
    } else if v < MIB {
        format!("{:.0} KB", v / 1024.0)
    } else if v < 1024.0 * MIB {
        format!("{:.0} MB", v / MIB)
    } else {
        format!("{:.1} GB", v / (1024.0 * MIB))
    }
}
