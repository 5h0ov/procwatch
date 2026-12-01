//! Disk space: what's taking space under a folder. Cross-platform (std only).
//!
//! The scan keeps folder sizes only, and folds folders under `KEEP_FOLDER` into their parent's
//! total: a whole drive holds millions of files and hundreds of thousands of folders, and keeping
//! them all cost ~250 MB. The files of the folder being viewed are read when it's opened (`files`).
//! Sizes come from the directory listing itself, without opening any file (which was ~10x slower
//! and made antivirus scan every file). Links and junctions aren't followed.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// Folders smaller than this are counted in their parent but not kept as their own entry.
pub const KEEP_FOLDER: u64 = 1 << 20;

#[derive(Debug, Default)]
pub struct Folder {
    pub name: Box<str>,
    /// Everything under this folder.
    pub bytes: u64,
    pub files: u64,
    /// Subfolders of at least `KEEP_FOLDER`, largest first.
    pub folders: Vec<Folder>,
    /// Bytes and count of the smaller subfolders folded in.
    pub small_folders: u64,
    pub small_bytes: u64,
    /// Bytes in files directly in this folder.
    pub own_bytes: u64,
    /// Subfolders that couldn't be read (permissions).
    pub skipped: u64,
}

/// Live progress, readable from another thread while a scan runs.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

/// Links and junctions: not followed. Only those: cloud-sync folders (OneDrive, Phone Link's
/// CrossDevice) are reparse points too, but real folders whose contents count. Rust's `is_symlink`
/// is true exactly for the link kinds (symbolic links and junctions).
fn is_link(m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink()
}

/// Scans `root`, splitting the top-level folders across threads. Stops early (returning what it
/// has) when `progress.cancel` is set.
pub fn scan(root: &Path, progress: &Arc<Progress>) -> Folder {
    let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
    let (mut top, subdirs) = list(root, name.into_boxed_str(), progress);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    let queue = std::sync::Mutex::new(subdirs);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let Some(d) = queue.lock().unwrap().pop() else { break };
                let n = d.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let sub = scan_dir(&d, n.into_boxed_str(), progress);
                results.lock().unwrap().push(sub);
            });
        }
    });
    for sub in results.into_inner().unwrap() {
        add(&mut top, sub);
    }
    top.folders.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    top
}

/// Reads one folder: its files' total (into a new `Folder`) and its subfolders to visit.
fn list(dir: &Path, name: Box<str>, progress: &Progress) -> (Folder, Vec<PathBuf>) {
    let mut f = Folder { name, ..Default::default() };
    let Ok(entries) = std::fs::read_dir(dir) else {
        f.skipped = 1;
        return (f, Vec::new());
    };
    let mut subdirs = Vec::new();
    for e in entries.flatten() {
        if progress.cancel.load(Ordering::Relaxed) {
            break;
        }
        // From the directory listing itself (no file is opened). Doesn't follow links.
        let Ok(m) = e.metadata() else { continue };
        if is_link(&m) {
            continue;
        }
        if m.is_dir() {
            subdirs.push(e.path());
        } else {
            f.own_bytes += m.len();
            f.files += 1;
            progress.files.fetch_add(1, Ordering::Relaxed);
            progress.bytes.fetch_add(m.len(), Ordering::Relaxed);
        }
    }
    f.bytes = f.own_bytes;
    (f, subdirs)
}

fn scan_dir(dir: &Path, name: Box<str>, progress: &Progress) -> Folder {
    let (mut f, subdirs) = list(dir, name, progress);
    for d in subdirs {
        if progress.cancel.load(Ordering::Relaxed) {
            break;
        }
        let n = d.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let sub = scan_dir(&d, n.into_boxed_str(), progress);
        add(&mut f, sub);
    }
    f.folders.sort_by_key(|d| std::cmp::Reverse(d.bytes));
    f.folders.shrink_to_fit();
    f
}

/// Adds a scanned subfolder to its parent, folding it in if it's small.
fn add(parent: &mut Folder, sub: Folder) {
    parent.bytes += sub.bytes;
    parent.files += sub.files;
    parent.skipped += sub.skipped;
    if sub.bytes >= KEEP_FOLDER {
        parent.folders.push(sub);
    } else {
        parent.small_folders += 1;
        parent.small_bytes += sub.bytes;
    }
}

/// The files directly in `dir`, largest first (read when a folder is opened in the view).
pub fn files(dir: &Path) -> Vec<(String, u64)> {
    let mut v: Vec<(String, u64)> = std::fs::read_dir(dir)
        .map(|it| {
            it.flatten()
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    (!m.is_dir() && !is_link(&m)).then(|| (e.file_name().to_string_lossy().into_owned(), m.len()))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    v
}

impl Folder {
    /// The folder at `path` (names from this folder down), if present.
    pub fn at(&self, path: &[Box<str>]) -> Option<&Folder> {
        let mut f = self;
        for n in path {
            f = f.folders.iter().find(|c| &c.name == n)?;
        }
        Some(f)
    }

    /// Takes a deleted item (`bytes`, `files`; a subfolder named `folder`, or files when `None`) off
    /// the folder at `parent_path` and every folder above it, so the view stays right without
    /// rescanning.
    pub fn remove(&mut self, parent_path: &[Box<str>], folder: Option<&str>, bytes: u64, files: u64) -> bool {
        if self.at(parent_path).is_none() {
            return false;
        }
        let mut f = self;
        f.bytes = f.bytes.saturating_sub(bytes);
        f.files = f.files.saturating_sub(files);
        for n in parent_path {
            f = f.folders.iter_mut().find(|c| &c.name == n).expect("checked above");
            f.bytes = f.bytes.saturating_sub(bytes);
            f.files = f.files.saturating_sub(files);
        }
        match folder {
            Some(name) => f.folders.retain(|c| &*c.name != name),
            None => f.own_bytes = f.own_bytes.saturating_sub(bytes),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("procwatch-scan-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// root: big.bin (2 MB); a/one.bin (1.5 MB); a/b/two.bin (1 MB) + 30 tiny files; small/x (10 B).
    fn tree(tag: &str) -> Dir {
        let d = Dir::new(tag);
        std::fs::create_dir_all(d.0.join("a/b")).unwrap();
        std::fs::create_dir_all(d.0.join("small")).unwrap();
        std::fs::write(d.0.join("big.bin"), vec![0u8; 2 << 20]).unwrap();
        std::fs::write(d.0.join("a/one.bin"), vec![0u8; 3 << 19]).unwrap();
        std::fs::write(d.0.join("a/b/two.bin"), vec![0u8; 1 << 20]).unwrap();
        for i in 0..30 {
            std::fs::write(d.0.join(format!("a/b/f{i}.txt")), vec![0u8; 10]).unwrap();
        }
        std::fs::write(d.0.join("small/x"), vec![0u8; 10]).unwrap();
        d
    }

    const TOTAL: u64 = (2 << 20) + (3 << 19) + (1 << 20) + 300 + 10;

    // Tiny folders are folded into their parent to save memory; catches their bytes going missing
    // from the totals when that happens.
    #[test]
    fn totals_include_folded_small_folders() {
        let d = tree("totals");
        let f = scan(&d.0, &Arc::new(Progress::default()));
        assert_eq!(f.bytes, TOTAL);
        assert_eq!(f.files, 34);
        // "small" (10 B) is folded into the root, "a" is kept.
        assert_eq!(f.folders.len(), 1);
        assert_eq!((f.small_folders, f.small_bytes), (1, 10));
        assert_eq!(f.own_bytes, 2 << 20);
        assert_eq!(f.at(&["a".into(), "b".into()]).unwrap().bytes, (1 << 20) + 300);
        assert_eq!(files(&d.0.join("a/b"))[0], ("two.bin".to_string(), 1 << 20));
    }

    // Catches a delete that only updates the folder it happened in, leaving parents and the root
    // showing the old size.
    #[test]
    fn deleting_updates_every_folder_above() {
        let d = tree("delete");
        let mut f = scan(&d.0, &Arc::new(Progress::default()));
        let b = (1 << 20) + 300;
        assert!(f.remove(&["a".into()], Some("b"), b, 31));
        assert_eq!(f.bytes, TOTAL - b);
        assert_eq!(f.at(&["a".into()]).unwrap().bytes, 3 << 19);
        assert!(f.remove(&[], None, 2 << 20, 1));
        assert_eq!(f.bytes, (3 << 19) + 10);
        assert!(!f.remove(&["nope".into()], None, 1, 1));
    }
}
