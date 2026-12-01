//! Command-line text helpers shared by the labels and the process tooltip.

/// Splits a Windows command line into arguments, keeping quoted parts (paths with spaces) whole.
pub fn split(c: &str) -> Vec<String> {
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    for ch in c.chars() {
        match ch {
            '"' => quoted = !quoted,
            ' ' | '\t' if !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Keeps a label to one glance.
pub fn short(s: &str) -> String {
    let s = s.trim().trim_matches('"');
    match s.char_indices().nth(40) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}
