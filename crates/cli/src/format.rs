//! Numbers and text sized for the terminal, shared by the plain output and `pw tui`.

pub fn dash() -> String {
    "-".into()
}

pub fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    }
}

/// Disk sizes as Task Manager shows them: whole 1024-based GB, so a "512 GB" drive reads 477 GB.
pub fn disk_gb(b: u64) -> String {
    format!("{:.0} GB", b as f64 / 1024f64.powi(3))
}

pub fn gb(b: u64) -> String {
    format!("{:.1} GB", b as f64 / 1024f64.powi(3))
}

/// Memory as the app shows it: whole MB with thousands separators, one decimal under 100 MB.
pub fn mb(b: u64) -> String {
    let mb = b as f64 / (1024.0 * 1024.0);
    if mb < 100.0 {
        return format!("{mb:.1} MB");
    }
    let s = (mb.round() as u64).to_string();
    let mut grouped = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    grouped + " MB"
}

pub fn rate(bps: f64) -> String {
    match bps {
        b if b >= 1024.0 * 1024.0 => format!("{:.1} MB/s", b / (1024.0 * 1024.0)),
        b if b >= 1024.0 => format!("{:.0} KB/s", b / 1024.0),
        b => format!("{b:.0} B/s"),
    }
}

/// A network rate in bits per second, as the app and Task Manager show it ("16.8 Mbps").
pub fn bits(bytes_per_s: f64) -> String {
    match bytes_per_s * 8.0 {
        b if b >= 1e9 => format!("{:.1} Gbps", b / 1e9),
        b if b >= 1e6 => format!("{:.1} Mbps", b / 1e6),
        b if b >= 1e3 => format!("{:.0} Kbps", b / 1e3),
        b => format!("{b:.0} bps"),
    }
}

/// How long ago, roughly: "45 s", "12 min", "3 h 5 min", "2 d 4 h".
pub fn ago(d: std::time::Duration) -> String {
    let s = d.as_secs();
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        3600..86400 => format!("{} h {} min", s / 3600, s % 3600 / 60),
        _ => format!("{} d {} h", s / 86400, s % 86400 / 3600),
    }
}

/// Columns a character takes in a terminal: 2 for East Asian wide characters and emoji, 0 for
/// combining marks and zero-width characters, 1 otherwise. The common ranges, not all of Unicode's
/// tables: enough that program names in Chinese, Japanese or Korean keep the columns aligned.
pub fn char_width(c: char) -> usize {
    match c as u32 {
        0..0x20 | 0x7f..0xa0 => 0,
        0x0300..=0x036f | 0x200b..=0x200f | 0xfe00..=0xfe0f => 0,
        0x1100..=0x115f
        | 0x2e80..=0x303e
        | 0x3041..=0x33ff
        | 0x3400..=0x4dbf
        | 0x4e00..=0x9fff
        | 0xa000..=0xa4cf
        | 0xac00..=0xd7a3
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f
        | 0xff00..=0xff60
        | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f
        | 0x1f900..=0x1f9ff
        | 0x20000..=0x3fffd => 2,
        _ => 1,
    }
}

pub fn width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// At most `w` columns, with "…" in place of what was cut.
pub fn clip(s: &str, w: usize) -> String {
    if width(s) <= w {
        return s.to_string();
    }
    if w == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = char_width(c);
        if used + cw > w - 1 {
            break;
        }
        out.push(c);
        used += cw;
    }
    out.push('…');
    out
}

/// Clipped to `w` columns and padded with spaces on the right (text) or left (numbers).
pub fn fit(s: &str, w: usize, right_align: bool) -> String {
    let c = clip(s, w);
    let pad = " ".repeat(w.saturating_sub(width(&c)));
    if right_align {
        pad + &c
    } else {
        c + &pad
    }
}

/// Eighths of a block for bars and sparklines.
const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// One column for a 0..=1 level.
pub fn level_char(frac: f32) -> char {
    BLOCKS[((frac.clamp(0.0, 1.0) * 7.0).round() as usize).min(7)]
}

/// The last `w` values (0..=1) as a sparkline, starting at the left so a short history sits next
/// to its label rather than alone at the far edge.
pub fn sparkline(values: &[f32], w: usize) -> String {
    let tail = &values[values.len().saturating_sub(w)..];
    tail.iter().map(|&v| level_char(v)).collect()
}

/// A bar `w` columns wide, filled to `frac`, and the rest as a light track.
pub fn bar(frac: f32, w: usize) -> (String, String) {
    let filled = ((frac.clamp(0.0, 1.0) * w as f32).round() as usize).min(w);
    ("█".repeat(filled), "·".repeat(w - filled))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Clipping counted chars, not columns: a Japanese process name took twice its column and
    // pushed every column after it to the right.
    #[test]
    fn wide_names_clip_to_columns() {
        let name = "ファイルエクスプローラー.exe";
        let c = clip(name, 10);
        assert!(width(&c) <= 10, "{c:?} is {} columns", width(&c));
        assert_eq!(width(&fit(name, 11, false)), 11);
    }
}
