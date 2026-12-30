//! Update checks: reading the latest GitHub release, comparing versions, and finding the files and
//! checksums an update needs. No network or OS calls here (the platform crate fetches, the app
//! decides when).

use serde::Deserialize;

/// Where releases are published. One request to this URL is the whole check.
pub const LATEST_URL: &str = "https://api.github.com/repos/5h0ov/procwatch/releases/latest";

/// The newest published release, with what an update needs from it.
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// "0.1.4" (no leading "v").
    pub version: String,
    /// The release notes (the changelog section for this version).
    pub notes: String,
    pub page: String,
    /// The Windows installer and the checksums file, when the release has them.
    pub installer: Option<Asset>,
    pub checksums: Option<Asset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    /// Bytes, as GitHub lists it.
    pub size: u64,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// The page of one version's release, with its notes.
pub fn release_page(version: &str) -> String {
    format!("https://github.com/5h0ov/procwatch/releases/tag/v{version}")
}

/// One paragraph of release notes, its Markdown marks removed.
#[derive(Clone, Debug, PartialEq)]
pub enum Note {
    /// "0.2.1 (2026-12-30)"
    Version(String),
    /// "Added", "Changed", "Fixed"
    Heading(String),
    Bullet(String),
    Text(String),
}

/// The changelog's released versions, newest first (without its introduction and Unreleased).
pub fn released(changelog: &str) -> &str {
    let mut from = 0;
    for line in changelog.split_inclusive('\n') {
        if line.starts_with("## ") && !line.starts_with("## Unreleased") {
            return &changelog[from..];
        }
        from += line.len();
    }
    ""
}

/// Reads release notes: the Markdown the changelog uses (headings, bullets, lines wrapped at 100).
pub fn notes(md: &str) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    // Whether the next line carries on the paragraph above.
    let mut open = false;
    for line in md.lines() {
        let t = line.trim();
        let note = if let Some(h) = t.strip_prefix("### ") {
            Note::Heading(plain(h))
        } else if let Some(v) = t.strip_prefix("## ") {
            Note::Version(plain(v))
        } else if let Some(b) = t.strip_prefix("- ") {
            Note::Bullet(b.into())
        } else if t.is_empty() {
            open = false;
            continue;
        } else if let (true, Some(Note::Bullet(s) | Note::Text(s))) = (open, out.last_mut()) {
            s.push(' ');
            s.push_str(t);
            continue;
        } else {
            Note::Text(t.into())
        };
        open = matches!(note, Note::Bullet(_) | Note::Text(_));
        out.push(note);
    }
    // After joining: a link or bold text can run over a line's end.
    for n in &mut out {
        if let Note::Bullet(s) | Note::Text(s) = n {
            *s = plain(s);
        }
    }
    out
}

/// Without `**`, backticks and link addresses ("[text](address)" is "text").
fn plain(s: &str) -> String {
    let mut s = s.replace("**", "").replace('`', "");
    while let Some(mid) = s.find("](") {
        let (Some(start), Some(len)) = (s[..mid].rfind('['), s[mid..].find(')')) else { break };
        s = format!("{}{}{}", &s[..start], &s[start + 1..mid], &s[mid + len + 1..]);
    }
    s
}

/// Reads GitHub's "latest release" answer. `None` for drafts, pre-releases or anything unreadable.
pub fn parse_latest(json: &str) -> Option<Release> {
    let r: GhRelease = serde_json::from_str(json).ok()?;
    if r.draft || r.prerelease {
        return None;
    }
    let version = r.tag_name.trim_start_matches('v').to_string();
    parse_version(&version)?;
    let pick = |want: &dyn Fn(&str) -> bool| {
        r.assets.iter().find(|a| want(&a.name)).map(|a| Asset {
            name: a.name.clone(),
            url: a.browser_download_url.clone(),
            size: a.size,
        })
    };
    Some(Release {
        installer: pick(&|n| n.ends_with("-setup.exe")),
        checksums: pick(&|n| n == "SHA256SUMS.txt"),
        notes: r.body.unwrap_or_default().trim().to_string(),
        page: r.html_url,
        version,
    })
}

/// "1.2.3" as numbers. `None` for anything else (pre-release tags like "1.2.3-rc1" included: an
/// update is only ever offered to a full release).
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut parts = v.trim().split('.');
    let n = |s: Option<&str>| s?.parse::<u64>().ok();
    let out = (n(parts.next())?, n(parts.next())?, n(parts.next())?);
    parts.next().is_none().then_some(out)
}

/// True when `latest` is a newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Whether `current` was installed over an older version, given the one last opened (empty when an
/// older version didn't write it down).
pub fn just_updated(seen: &str, current: &str) -> bool {
    seen.is_empty() || is_newer(current, seen)
}

/// Whether a downloaded file is the installer ("procwatch-0.2.1-setup.exe") of a version newer than
/// `current`, so still waiting to be run.
pub fn is_waiting(file: &str, current: &str) -> bool {
    file.strip_prefix("procwatch-").and_then(|f| f.strip_suffix("-setup.exe")).is_some_and(|v| is_newer(v, current))
}

/// The SHA-256 listed for `file` in a `sha256sum` output ("<hex>  <name>", or "<hex> *<name>" in
/// binary mode), as bytes.
pub fn checksum_for(sums: &str, file: &str) -> Option<[u8; 32]> {
    sums.lines().find_map(|line| {
        let (hex, name) = line.trim().split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        (name == file).then(|| decode_hex(hex)).flatten()
    })
}

fn decode_hex(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Compared as text, "0.1.10" sorts before "0.1.9", so 0.1.9 would never be offered 0.1.10.
    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(!is_newer("0.1.9", "0.1.10"));
        assert!(!is_newer("0.1.4", "0.1.4"));
        // A pre-release or a malformed tag is never offered.
        assert!(!is_newer("0.2.0-rc1", "0.1.4"));
        assert!(!is_newer("", "0.1.4"));
    }

    // Wrong one way, a finished download is thrown away at the next start; wrong the other, the
    // installer that just ran stays in Temp forever.
    #[test]
    fn only_a_newer_installer_is_waiting() {
        assert!(is_waiting("procwatch-0.2.10-setup.exe", "0.2.9"));
        assert!(!is_waiting("procwatch-0.2.1-setup.exe", "0.2.1"));
        assert!(!is_waiting("procwatch-0.2.0-setup.exe", "0.2.1"));
    }

    // Read from the real file: catches a change to the changelog's layout leaving What's new empty,
    // showing unreleased changes, or cutting bullets off where their line wraps.
    #[test]
    fn whats_new_reads_the_changelog() {
        let all = notes(released(include_str!("../../../CHANGELOG.md")));
        assert!(matches!(&all[0], Note::Version(v) if v.starts_with(|c: char| c.is_ascii_digit())), "{:?}", all[0]);
        assert_eq!(
            all.last(),
            Some(&Note::Bullet("Installer: no administrator rights needed, updates in place, clean uninstall.".into()))
        );
        let wrapped = "card edges are clearer, and GitHub Light's cards stand out from the page.";
        assert!(all
            .iter()
            .any(|n| matches!(n, Note::Bullet(b) if b.starts_with("Themes are") && b.ends_with(wrapped))));
        assert!(all.iter().any(|n| matches!(n, Note::Bullet(b) | Note::Text(b) if b.contains("open an issue with"))));
    }

    // `sha256sum` writes two spaces (text mode) or " *" (binary mode) before the name; a file whose
    // name only ends with the wanted one must not match.
    #[test]
    fn checksum_lines_from_sha256sum() {
        let h = "ab".repeat(32);
        let sums = format!(
            "{h}  old-procwatch-0.1.4-setup.exe\n{}  procwatch-0.1.4-setup.exe\n{h} *procwatch-0.1.4-windows-x64-portable.zip\n",
            "cd".repeat(32)
        );
        assert_eq!(checksum_for(&sums, "procwatch-0.1.4-setup.exe"), Some([0xcd; 32]));
        assert_eq!(checksum_for(&sums, "procwatch-0.1.4-windows-x64-portable.zip"), Some([0xab; 32]));
        assert_eq!(checksum_for(&sums, "missing.exe"), None);
    }
}
