use procwatch_core::settings::{load, save, Column, Settings, Theme};
use procwatch_core::update::just_updated;
use std::fs;

/// A settings path in its own temporary folder, deleted when the test ends (each run used to leave
/// its folders in the user's Temp for good).
struct Tmp(std::path::PathBuf);

impl std::ops::Deref for Tmp {
    type Target = std::path::PathBuf;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<std::path::Path> for Tmp {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        if let Some(d) = self.0.parent() {
            let _ = fs::remove_dir_all(d);
        }
    }
}

fn tmp(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("procwatch-test-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Tmp(d.join("settings.toml"))
}

// Catches a field that saves but doesn't load back (renamed key, serde attribute slip).
#[test]
fn roundtrip() {
    let p = tmp("roundtrip");
    let s =
        Settings { refresh_ms: 2000, theme: Theme::Dark, layout_json: Some("{\"a\":1}".into()), ..Default::default() };
    save(&p, &s).unwrap();
    assert_eq!(load(&p), s);
}

// First run has no file; catches that being treated as an error.
#[test]
fn missing_file_gives_defaults() {
    assert_eq!(load(&tmp("missing")), Settings::default());
}

// A damaged file must not stop the app starting, nor be silently overwritten: it's kept as .bak.
#[test]
fn corrupt_file_gives_defaults_and_backup() {
    let p = tmp("corrupt");
    fs::write(&p, "this is = = not toml [[[").unwrap();
    // All history is kept: back on the 30-day default, the next start deleted every older day.
    assert_eq!(load(&p), Settings { history_days: 0, ..Default::default() });
    let bak = p.with_extension("toml.bak");
    assert_eq!(fs::read_to_string(bak).unwrap(), "this is = = not toml [[[");
}

// Settings that can't be read, or were removed, must not bring back the 30-day limit: the next start
// would delete all older history.
#[test]
fn unreadable_or_removed_settings_keep_all_history() {
    let p = tmp("unreadable");
    fs::write(&p, [0xff, 0xfe, 0x00]).unwrap(); // not text, so reading it fails
    assert_eq!(load(&p).history_days, 0);
    fs::remove_file(&p).unwrap();
    assert_eq!(load(&p).history_days, 30, "new install");
    fs::create_dir(p.with_file_name("history")).unwrap();
    assert_eq!(load(&p).history_days, 0, "removed");
}

// Files from older or newer versions must load; catches a missing `#[serde(default)]` or a
// strict "deny unknown fields" throwing away the whole file.
#[test]
fn unknown_fields_ignored_and_missing_fields_defaulted() {
    let p = tmp("old");
    fs::write(&p, "version = 1\nrefresh_ms = 500\nsome_future_field = true\n").unwrap();
    let s = load(&p);
    assert_eq!(s.refresh_ms, 500);
    assert_eq!(s.columns, Settings::default().columns);
}

// A hand-edited refresh of 0 would make the collector spin a core; catches the clamp missing.
#[test]
fn invalid_refresh_is_clamped() {
    let p = tmp("clamp");
    fs::write(&p, "refresh_ms = 0\n").unwrap();
    assert_eq!(load(&p).refresh_ms, 500);
}

// "What's new" shows once after an update; catches it greeting every new install, or never showing
// for people updating from a version that didn't save which one was last opened.
#[test]
fn only_an_update_offers_whats_new() {
    let now = env!("CARGO_PKG_VERSION");
    let p = tmp("seen");
    assert!(!just_updated(&load(&p).seen_version, now), "new install");
    fs::write(&p, "refresh_ms = 1000\n").unwrap();
    assert!(just_updated(&load(&p).seen_version, now), "file from an older version");
    save(&p, &Settings { seen_version: now.into(), ..Default::default() }).unwrap();
    assert!(!just_updated(&load(&p).seen_version, now), "already opened");
}

// Saving writes a temp file then renames it (so a crash can't leave half a file); catches the
// temp file being left behind.
#[test]
fn save_leaves_no_temp_file() {
    let p = tmp("atomic");
    save(&p, &Settings::default()).unwrap();
    let names: Vec<_> = fs::read_dir(p.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from("settings.toml")]);
}

// Users who never changed the columns get the new default set; catches the old default list
// sticking (new columns never appear) after an upgrade.
#[test]
fn old_column_list_still_loads() {
    let p = tmp("oldcols");
    fs::write(&p, "columns = [\"Name\", \"Pid\", \"Memory\", \"Cpu\", \"Power\", \"Disk\"]\n").unwrap();
    assert_eq!(load(&p).columns, Settings::default().columns);
}

// Catches a newly added column whose saved name doesn't load back, dropping the whole list.
#[test]
fn every_column_roundtrips() {
    let p = tmp("allcols");
    let s = Settings { columns: Column::ALL.to_vec(), ..Default::default() };
    save(&p, &s).unwrap();
    assert_eq!(load(&p).columns, Column::ALL.to_vec());
}

// Only the untouched old default is upgraded; catches the migration overwriting a column list
// the user chose.
#[test]
fn customised_columns_are_not_migrated() {
    let p = tmp("custom");
    fs::write(&p, "columns = [\"Name\", \"Disk\", \"Cpu\"]\n").unwrap();
    assert_eq!(load(&p).columns, vec![Column::Name, Column::Disk, Column::Cpu]);
}
