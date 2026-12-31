//! Disk space: what's taking space under a folder. Cross-platform (std only).
//!
//! The scan keeps folder sizes only, and folds folders under `KEEP_FOLDER` into their parent's
//! total: a whole drive holds millions of files and hundreds of thousands of folders, and keeping
//! them all cost ~250 MB. The files of the folder being viewed are read when it's opened (`files`).
//! Sizes come from the directory listing itself, without opening any file (which was ~10x slower
//! and made antivirus scan every file), and nothing is written. Links and junctions aren't followed.
//! A file with several names (hard links) is stored once, so every folder counts it once, however many
//! of the names are under it; two folders that share it both count it. Files a cloud service keeps online only have a size but take no space here, so they're added up
//! separately.
use std::collections::hash_map::Entry::{Occupied, Vacant};
use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

/// Folders smaller than this are counted in their parent but not kept as their own entry, until their
/// parent is opened (`small_folders`).
pub const KEEP_FOLDER: u64 = 1 << 20;

/// Threads scanning at once. Measured on a fast SSD: twice as many gain a tenth, for the same work.
const THREADS: usize = 8;

/// One thing in a folder. Links and junctions are left out.
pub struct Entry<'a> {
    pub name: &'a OsStr,
    pub folder: bool,
    /// Space it takes on this disk.
    pub bytes: u64,
    /// Its size when a cloud service keeps it online only, else 0.
    pub online: u64,
    /// The same for every name of one file (hard links), when the OS can tell.
    pub id: Option<u64>,
}

/// Calls back with everything directly in a folder.
pub type List = fn(&Path, &mut dyn FnMut(Entry)) -> std::io::Result<()>;

/// How the OS lists a folder (`procwatch_platform::disk_source`).
#[derive(Clone, Copy)]
pub struct Source {
    pub list: List,
    /// Called first on each thread that lists folders, which is only used for that: lets other programs go
    /// before it, and uses the rights procwatch has to read every folder.
    pub prepare: fn(),
}

#[derive(Debug, Default)]
pub struct Folder {
    pub name: Box<str>,
    /// Everything under this folder that's on this disk, each file once: less than its parts added up
    /// when they share files.
    pub bytes: u64,
    /// The size of the files under it that are only online.
    pub online: u64,
    pub files: u64,
    /// Subfolders of at least `KEEP_FOLDER` (online files included), largest first.
    pub folders: Vec<Folder>,
    /// Bytes and count of the smaller subfolders folded in.
    pub small_folders: u64,
    pub small_bytes: u64,
    /// Bytes in files directly in this folder.
    pub own_bytes: u64,
    /// Subfolders that couldn't be read (permissions).
    pub skipped: u64,
    /// Its number in the scan.
    pub index: u32,
}

/// Live progress, readable from another thread while a scan runs.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    /// What further names of files already in `bytes` would add (hard links).
    pub repeated: AtomicU64,
    pub cancel: AtomicBool,
}

/// Lists a folder with the standard library, for systems and drives without a better way. Links and
/// junctions are left out, but only those: cloud-sync folders are reparse points on Windows too, and
/// their contents count. `is_symlink` is true exactly for the link kinds.
pub fn list_std(dir: &Path, each: &mut dyn FnMut(Entry)) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)?.flatten() {
        // From the directory listing itself where the OS allows. Doesn't follow links.
        let Ok(m) = e.metadata() else { continue };
        if !m.file_type().is_symlink() {
            each(Entry { name: &e.file_name(), folder: m.is_dir(), bytes: m.len(), online: 0, id: None });
        }
    }
    Ok(())
}

/// A folder being scanned, until everything under it is in.
struct Open {
    folder: Mutex<Folder>,
    /// Its own listing and its subfolders still to finish.
    left: AtomicUsize,
    parent: Option<Arc<Open>>,
    /// Subfolders smaller than this are folded in.
    keep: u64,
}

/// Folders waiting to be listed, and how many are being listed now (which may add more).
#[derive(Default)]
struct Queue {
    waiting: Vec<(PathBuf, Arc<Open>)>,
    busy: usize,
}

/// Files seen, to notice those with several names (hard links).
#[derive(Default)]
struct Seen {
    /// The folder (its `Folder::index`) each file was first seen in.
    first: HashMap<u64, u32>,
    /// Every further time: the file, the folder and its size.
    again: Vec<(u64, u32, u64)>,
}

struct Scan<'a> {
    progress: &'a Progress,
    source: Source,
    queue: Mutex<Queue>,
    changed: Condvar,
    /// Each folder's parent, by `Folder::index`. The root is its own; the others come after theirs.
    parents: Mutex<Vec<u32>>,
    /// Split up so the threads rarely wait for each other.
    seen: [Mutex<Seen>; 64],
    /// Subfolders of the root to leave out.
    skip: &'a HashSet<OsString>,
}

/// Scans `root`. Every folder goes through one queue, so the threads stay busy even when nearly
/// everything is under one folder. Stops early (returning what it has) when `progress.cancel` is set.
pub fn scan(root: &Path, progress: &Progress, source: Source) -> Folder {
    walk(root, progress, source, KEEP_FOLDER, &HashSet::new())
}

/// The subfolders of `dir` that a scan folded in (all but `kept`), for `Folder::fill`.
pub fn small_folders(dir: &Path, kept: &HashSet<OsString>, source: Source) -> Vec<Folder> {
    walk(dir, &Progress::default(), source, 0, kept).folders
}

/// `scan`, folding in subfolders of the root under `keep` bytes and leaving out those in `skip`.
fn walk(root: &Path, progress: &Progress, source: Source, keep: u64, skip: &HashSet<OsString>) -> Folder {
    let name = root.file_name().map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned());
    let top = Arc::new(Open { keep, ..Open::new(name, 0, None) });
    let scan = Scan {
        progress,
        source,
        queue: Mutex::new(Queue { waiting: vec![(root.to_path_buf(), top.clone())], busy: 0 }),
        changed: Condvar::new(),
        parents: Mutex::new(vec![0]),
        seen: std::array::from_fn(|_| Default::default()),
        skip,
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(THREADS) {
            s.spawn(|| scan.work());
        }
    });
    let mut folder = std::mem::take(&mut *top.folder.lock().unwrap());
    if !progress.cancel.load(Ordering::Relaxed) {
        let parents = scan.parents.into_inner().unwrap();
        let repeats = repeats(&parents, scan.seen.into_iter().map(|s| s.into_inner().unwrap()));
        count_once(&mut folder, &parents, &repeats);
    }
    folder
}

impl Scan<'_> {
    fn work(&self) {
        (self.source.prepare)();
        while let Some((dir, open)) = self.next() {
            let mut found = Vec::new();
            if !self.progress.cancel.load(Ordering::Relaxed) {
                found = self.list(&dir, &open);
            }
            open.left.fetch_add(found.len(), Ordering::Relaxed);
            {
                let mut q = self.queue.lock().unwrap();
                q.waiting.append(&mut found);
                q.busy -= 1;
            }
            self.changed.notify_all();
            finish(open);
        }
    }

    /// The next folder to list; `None` when the scan is over.
    fn next(&self) -> Option<(PathBuf, Arc<Open>)> {
        let mut q = self.queue.lock().unwrap();
        loop {
            // The newest first: goes deep before wide, so few folders wait at a time.
            if let Some(next) = q.waiting.pop() {
                q.busy += 1;
                return Some(next);
            }
            if q.busy == 0 {
                return None;
            }
            q = self.changed.wait(q).unwrap();
        }
    }

    /// Adds up a folder's own files, and returns its subfolders.
    fn list(&self, dir: &Path, open: &Arc<Open>) -> Vec<(PathBuf, Arc<Open>)> {
        let index = open.folder.lock().unwrap().index;
        let (mut bytes, mut online, mut files, mut repeated) = (0, 0, 0, 0);
        let mut found = Vec::new();
        let read = (self.source.list)(dir, &mut |e| {
            if e.folder {
                if index != 0 || !self.skip.contains(e.name) {
                    found.push(e.name.to_os_string());
                }
                return;
            }
            files += 1;
            bytes += e.bytes;
            online += e.online;
            if let Some(id) = e.id.filter(|_| e.bytes > 0) {
                let seen = &mut *self.seen[(id % 64) as usize].lock().unwrap();
                match seen.first.entry(id) {
                    Vacant(v) => {
                        v.insert(index);
                    }
                    Occupied(_) => {
                        seen.again.push((id, index, e.bytes));
                        repeated += e.bytes;
                    }
                }
            }
        });
        self.progress.files.fetch_add(files, Ordering::Relaxed);
        self.progress.bytes.fetch_add(bytes - repeated, Ordering::Relaxed);
        self.progress.repeated.fetch_add(repeated, Ordering::Relaxed);
        {
            let mut f = open.folder.lock().unwrap();
            f.bytes = bytes;
            f.own_bytes = bytes;
            f.online = online;
            f.files = files;
            f.skipped = read.is_err() as u64;
        }
        let first = {
            let mut parents = self.parents.lock().unwrap();
            let first = parents.len();
            parents.resize(first + found.len(), index);
            first as u32
        };
        let sub = |(n, i): (OsString, u32)| {
            (dir.join(&n), Arc::new(Open::new(n.to_string_lossy().into_owned(), i, Some(open.clone()))))
        };
        found.into_iter().zip(first..).map(sub).collect()
    }
}

impl Open {
    fn new(name: String, index: u32, parent: Option<Arc<Open>>) -> Self {
        let folder = Folder { name: name.into_boxed_str(), index, ..Default::default() };
        Self { folder: Mutex::new(folder), left: AtomicUsize::new(1), parent, keep: KEEP_FOLDER }
    }
}

/// One part of a folder is in. Once all of it is, adds the folder to its parent, and so on up.
fn finish(mut open: Arc<Open>) {
    while open.left.fetch_sub(1, Ordering::AcqRel) == 1 {
        let mut folder = open.folder.lock().unwrap();
        folder.folders.shrink_to_fit();
        let Some(parent) = open.parent.clone() else { return };
        add(&mut parent.folder.lock().unwrap(), std::mem::take(&mut *folder), parent.keep);
        drop(folder);
        open = parent;
    }
}

/// How many bytes each folder (by `Folder::index`) counted more than once, because files under it
/// have several names there.
fn repeats(parents: &[u32], seen: impl Iterator<Item = Seen>) -> Vec<u64> {
    // Where each folder comes when walking the tree top to bottom, from how many are under each one.
    let mut under = vec![1u32; parents.len()];
    for i in (1..parents.len()).rev() {
        under[parents[i] as usize] += under[i];
    }
    let mut place = vec![0u32; parents.len()];
    let mut next = vec![1u32; parents.len()];
    for i in 1..parents.len() {
        let p = parents[i] as usize;
        place[i] = place[p] + next[p];
        next[p] += under[i];
    }
    let mut extra = vec![0u64; parents.len()];
    let mut at = Vec::new();
    for mut s in seen {
        s.again.sort_unstable();
        for names in s.again.chunk_by(|a, b| a.0 == b.0) {
            let (id, _, bytes) = names[0];
            at.clear();
            at.extend(names.iter().map(|n| n.1).chain([s.first[&id]]));
            at.sort_unstable_by_key(|&f| place[f as usize]);
            // In that order, a folder holding n of the names holds n - 1 neighbouring pairs, and each
            // pair is one count too many from the folder where the two meet upwards.
            for pair in at.windows(2) {
                let (mut a, mut b) = (pair[0], pair[1]);
                while a != b {
                    if a > b {
                        a = parents[a as usize];
                    } else {
                        b = parents[b as usize];
                    }
                }
                extra[a as usize] += bytes;
            }
        }
    }
    for i in (1..parents.len()).rev() {
        extra[parents[i] as usize] += extra[i];
    }
    extra
}

/// Takes `repeats` off every folder, and sorts the subfolders by what's left.
fn count_once(f: &mut Folder, parents: &[u32], repeats: &[u64]) {
    // Folders folded into their parent aren't in the tree any more: go over all of them once.
    let mut small = vec![0u64; parents.len()];
    for i in 1..parents.len() {
        small[parents[i] as usize] += repeats[i];
    }
    fn fix(f: &mut Folder, repeats: &[u64], small: &[u64]) {
        let i = f.index as usize;
        let kept: u64 = f.folders.iter().map(|c| repeats[c.index as usize]).sum();
        f.bytes -= repeats[i];
        f.small_bytes -= small[i] - kept;
        for c in &mut f.folders {
            fix(c, repeats, small);
        }
        f.folders.sort_by_key(|d| std::cmp::Reverse((d.bytes, d.online)));
    }
    fix(f, repeats, &small);
}

/// Adds a scanned subfolder to its parent, folding it in if it's small.
fn add(parent: &mut Folder, sub: Folder, keep: u64) {
    parent.bytes += sub.bytes;
    parent.online += sub.online;
    parent.files += sub.files;
    parent.skipped += sub.skipped;
    if sub.bytes + sub.online >= keep {
        parent.folders.push(sub);
    } else {
        parent.small_folders += 1;
        parent.small_bytes += sub.bytes;
    }
}

/// A file in the folder being viewed.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    /// On this disk: 0 when it's only online.
    pub bytes: u64,
    /// Its size when it's only online, else 0.
    pub online: u64,
}

/// The files directly in `dir`, largest first (read when a folder is opened in the view).
pub fn files(dir: &Path, source: Source) -> Vec<File> {
    let mut v = Vec::new();
    let read = || {
        (source.prepare)();
        let _ = (source.list)(dir, &mut |e| {
            if !e.folder {
                v.push(File { name: e.name.to_string_lossy().into_owned(), bytes: e.bytes, online: e.online });
            }
        });
    };
    std::thread::scope(|s| {
        s.spawn(read);
    });
    v.sort_by_key(|f| std::cmp::Reverse((f.bytes, f.online)));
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

    /// Puts the folders that were folded into the one at `path` in as their own entries.
    pub fn fill(&mut self, path: &[Box<str>], small: Vec<Folder>) {
        let mut f = self;
        for n in path {
            let Some(next) = f.folders.iter_mut().find(|c| &c.name == n) else { return };
            f = next;
        }
        // Already done, if it was opened twice in a row.
        if f.small_folders > 0 {
            f.folders.extend(small);
            f.folders.sort_by_key(|d| std::cmp::Reverse((d.bytes, d.online)));
            (f.small_folders, f.small_bytes) = (0, 0);
        }
    }

    /// Takes a deleted item (its sizes and file count; a subfolder named `folder`, or files when `None`) off
    /// the folder at `parent_path` and every folder above it, so the view stays right without
    /// rescanning.
    pub fn remove(
        &mut self,
        parent_path: &[Box<str>],
        folder: Option<&str>,
        bytes: u64,
        online: u64,
        files: u64,
    ) -> bool {
        if self.at(parent_path).is_none() {
            return false;
        }
        let take = |f: &mut Folder| {
            f.bytes = f.bytes.saturating_sub(bytes);
            f.online = f.online.saturating_sub(online);
            f.files = f.files.saturating_sub(files);
        };
        let mut f = self;
        take(f);
        for n in parent_path {
            f = f.folders.iter_mut().find(|c| &c.name == n).expect("checked above");
            take(f);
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

    const STD: Source = Source { list: list_std, prepare: || {} };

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
        let mut f = scan(&d.0, &Progress::default(), STD);
        assert_eq!(f.bytes, TOTAL);
        assert_eq!(f.files, 34);
        // "small" (10 B) is folded into the root, "a" is kept.
        assert_eq!(f.folders.len(), 1);
        assert_eq!((f.small_folders, f.small_bytes), (1, 10));
        // Opened: the small one gets its own entry, the kept one isn't added again.
        let kept = f.folders.iter().map(|c| (&*c.name).into()).collect();
        for _ in 0..2 {
            f.fill(&[], small_folders(&d.0, &kept, STD));
        }
        assert_eq!((f.folders.len(), &*f.folders[1].name, f.folders[1].bytes, f.bytes), (2, "small", 10, TOTAL));
        assert_eq!(f.own_bytes, 2 << 20);
        assert_eq!(f.at(&["a".into(), "b".into()]).unwrap().bytes, (1 << 20) + 300);
        let first = File { name: "two.bin".into(), bytes: 1 << 20, online: 0 };
        assert_eq!(files(&d.0.join("a/b"), STD)[0], first);
    }

    // Catches a delete that only updates the folder it happened in, leaving parents and the root
    // showing the old size.
    #[test]
    fn deleting_updates_every_folder_above() {
        let d = tree("delete");
        let mut f = scan(&d.0, &Progress::default(), STD);
        let b = (1 << 20) + 300;
        assert!(f.remove(&["a".into()], Some("b"), b, 0, 31));
        assert_eq!(f.bytes, TOTAL - b);
        assert_eq!(f.at(&["a".into()]).unwrap().bytes, 3 << 19);
        assert!(f.remove(&[], None, 2 << 20, 0, 1));
        assert_eq!(f.bytes, (3 << 19) + 10);
        assert!(!f.remove(&["nope".into()], None, 1, 0, 1));
    }

    // Phone Link's folder counted 25 GB of photos that are only on the phone. Also catches such a
    // folder being folded away as "small", which would hide where they are.
    #[test]
    fn online_only_files_take_no_space() {
        let d = tree("online");
        // Pretend the 1 MB file is only online.
        let list: List = |dir, each| {
            list_std(dir, &mut |e| {
                let away = !e.folder && e.bytes == 1 << 20;
                each(if away { Entry { bytes: 0, online: e.bytes, ..e } } else { e })
            })
        };
        let mut f = scan(&d.0, &Progress::default(), Source { list, ..STD });
        assert_eq!((f.bytes, f.online), (TOTAL - (1 << 20), 1 << 20));
        assert_eq!(f.files, 34);
        let b = f.at(&["a".into(), "b".into()]).expect("kept though little of it is here");
        assert_eq!((b.bytes, b.online), (300, 1 << 20));
        assert!(f.remove(&["a".into()], Some("b"), 300, 1 << 20, 31));
        assert_eq!((f.bytes, f.online), (TOTAL - (1 << 20) - 300, 0));
    }

    // Folders finish in any order on several threads. Catches one being added to its parent before all
    // of it is in, or never: thousands of small folders, deep and wide, many times over.
    #[test]
    fn nothing_is_lost_between_threads() {
        // A made-up disk: 6 levels of 5 folders, each folder with one 1 MB file.
        let list: List = |dir, each| {
            if dir.components().count() <= 6 {
                for n in ["a", "b", "c", "d", "e"] {
                    each(Entry { name: n.as_ref(), folder: true, bytes: 0, online: 0, id: None });
                }
            }
            each(Entry { name: "f".as_ref(), folder: false, bytes: 1 << 20, online: 0, id: Some(7) });
            Ok(())
        };
        let folders: u64 = (0..=6).map(|level| 5u64.pow(level)).sum();
        for _ in 0..20 {
            let progress = Progress::default();
            let f = scan(Path::new("root"), &progress, Source { list, ..STD });
            assert_eq!(f.files, folders);
            assert_eq!(f.folders.len(), 5);
            // Every file is the same one: each folder has it once.
            assert_eq!((f.bytes, f.folders[4].bytes, f.folders[0].folders[0].bytes), (1 << 20, 1 << 20, 1 << 20));
            assert_eq!(progress.repeated.load(Ordering::Relaxed), (folders - 1) << 20);
        }
    }

    // One stored file under three names. Catches a folder counting it once per name, which showed the
    // Windows folder a third too large, or taking it off a folder that has only one of the names.
    #[test]
    fn a_file_with_several_names_counts_once_in_each_folder() {
        let list: List = |dir, each| {
            let mut entry = |name: &str, folder, mb: u64, id| {
                each(Entry { name: name.as_ref(), folder, bytes: mb << 20, online: 0, id })
            };
            match dir.file_name().unwrap().to_str().unwrap() {
                "root" => ["a", "b"].map(|n| entry(n, true, 0, None)).len(),
                "a" => ["x", "y"].map(|n| entry(n, true, 0, None)).len(),
                "x" => [entry("one", false, 10, Some(1)), entry("own", false, 3, Some(2))].len(),
                "y" => [entry("two", false, 10, Some(1))].len(),
                _ => [entry("three", false, 10, Some(1)), entry("other", false, 5, Some(3))].len(),
            };
            Ok(())
        };
        let f = scan(Path::new("root"), &Progress::default(), Source { list, ..STD });
        let mb = |path: &[&str]| f.at(&path.iter().map(|&n| n.into()).collect::<Vec<_>>()).unwrap().bytes >> 20;
        assert_eq!([mb(&[]), mb(&["a"]), mb(&["b"]), mb(&["a", "x"]), mb(&["a", "y"])], [18, 13, 15, 13, 10]);
    }
}
