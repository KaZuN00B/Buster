//! Folder-walking indexer for drives that have no MFT to read: exFAT, FAT32, ReFS, USB sticks, network shares.
//! `scan` walks the tree in parallel; `Tree::resync_dir` re-lists one directory and turns the difference into index
//! changes; `watch` feeds it from `ReadDirectoryChangesW`. File ids are synthetic (a counter per drive).

mod drives;
mod watch;

pub use drives::{drives, DriveInfo, DriveKind};
pub use watch::{watch, WatchEnd};

use buster_core::{Change, OwnedRecord};
use rayon::prelude::*;
use std::collections::HashMap;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const ROOT_ID: u64 = 5;
const ATTR_DIR: u32 = 0x10;
const ATTR_REPARSE: u32 = 0x400;

struct Raw {
    name: String,
    attrs: u32,
    size: u64,
    mtime: u64,
    ctime: u64,
}

impl Raw {
    fn is_dir(&self) -> bool {
        self.attrs & ATTR_DIR != 0
    }
    /// Directory we walk into (junctions and symlinks are listed but never followed, which avoids loops).
    fn descend(&self) -> bool {
        self.is_dir() && self.attrs & ATTR_REPARSE == 0
    }
}

#[derive(Clone)]
struct Entry {
    id: u64,
    name: String,
    descend: bool,
    attrs: u32,
    size: u64,
    mtime: u64,
    ctime: u64,
}

struct DirNode {
    parent: u64,
    name: String,
    /// Children keyed by lowercase name.
    entries: HashMap<String, Entry>,
}

/// In-memory picture of one walked drive, kept so a changed directory can be diffed against what the index has.
pub struct Tree {
    letter: u8,
    root: PathBuf,
    next_id: u64,
    dirs: HashMap<u64, DirNode>,
}

fn read_dir_raw(path: &Path) -> io::Result<Vec<Raw>> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(path)? {
        let Ok(e) = e else { continue };
        let Ok(md) = e.metadata() else { continue };
        let attrs = md.file_attributes();
        out.push(Raw {
            name: e.file_name().to_string_lossy().into_owned(),
            attrs,
            size: if attrs & ATTR_DIR != 0 {
                0
            } else {
                md.file_size()
            },
            mtime: md.last_write_time(),
            ctime: md.creation_time(),
        });
    }
    Ok(out)
}

impl Tree {
    fn new(letter: u8, root: PathBuf) -> Tree {
        let mut dirs = HashMap::new();
        dirs.insert(
            ROOT_ID,
            DirNode {
                parent: ROOT_ID,
                name: ".".into(),
                entries: HashMap::new(),
            },
        );
        Tree {
            letter,
            root,
            next_id: 100,
            dirs,
        }
    }

    pub fn letter(&self) -> u8 {
        self.letter
    }

    fn alloc(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn path_of(&self, mut id: u64) -> PathBuf {
        let mut parts = Vec::new();
        while id != ROOT_ID {
            let Some(n) = self.dirs.get(&id) else { break };
            parts.push(n.name.as_str());
            id = n.parent;
        }
        let mut p = self.root.clone();
        p.extend(parts.iter().rev());
        p
    }

    fn record(&self, e: &Entry, parent: u64) -> OwnedRecord {
        OwnedRecord {
            volume: self.letter,
            file_id: e.id,
            parent_id: parent,
            name: e.name.clone(),
            size: e.size,
            mtime: e.mtime,
            ctime: e.ctime,
            attrs: e.attrs,
        }
    }

    fn root_record(&self) -> OwnedRecord {
        OwnedRecord {
            volume: self.letter,
            file_id: ROOT_ID,
            parent_id: ROOT_ID,
            name: ".".into(),
            size: 0,
            mtime: 0,
            ctime: 0,
            attrs: ATTR_DIR,
        }
    }

    /// Insert `raw` under `dir`, returning the new entry.
    fn add(&mut self, dir: u64, raw: &Raw) -> Entry {
        let id = self.alloc();
        let e = Entry {
            id,
            name: raw.name.clone(),
            descend: raw.descend(),
            attrs: raw.attrs,
            size: raw.size,
            mtime: raw.mtime,
            ctime: raw.ctime,
        };
        if e.descend {
            self.dirs.insert(
                id,
                DirNode {
                    parent: dir,
                    name: raw.name.clone(),
                    entries: HashMap::new(),
                },
            );
        }
        e
    }

    /// Delete an entry and everything below it, reporting each record as removed.
    fn remove(&mut self, e: &Entry, out: &mut Vec<Change>) {
        out.push(((self.letter, e.id), Vec::new()));
        if let Some(node) = self.dirs.remove(&e.id) {
            for child in node.entries.into_values() {
                self.remove(&child, out);
            }
        }
    }

    /// Walk a new directory sequentially (used for folders that appear while watching).
    fn scan_subtree(&mut self, start: u64, out: &mut Vec<Change>) {
        let mut stack = vec![start];
        while let Some(dir) = stack.pop() {
            let raws = read_dir_raw(&self.path_of(dir)).unwrap_or_default();
            for r in raws {
                let e = self.add(dir, &r);
                out.push(((self.letter, e.id), vec![self.record(&e, dir)]));
                if e.descend {
                    stack.push(e.id);
                }
                self.dirs
                    .get_mut(&dir)
                    .unwrap()
                    .entries
                    .insert(r.name.to_lowercase(), e);
            }
        }
    }

    /// Re-list one directory and return what changed: new, removed (with their whole subtrees) and modified entries.
    pub fn resync_dir(&mut self, dir: u64) -> Vec<Change> {
        let mut out = Vec::new();
        if !self.dirs.contains_key(&dir) {
            return out;
        }
        let Ok(actual) = read_dir_raw(&self.path_of(dir)) else {
            if dir != ROOT_ID {
                // the directory itself is gone: drop it from its parent and report the whole subtree removed
                let (parent, name) = {
                    let n = &self.dirs[&dir];
                    (n.parent, n.name.to_lowercase())
                };
                if let Some(e) = self
                    .dirs
                    .get_mut(&parent)
                    .and_then(|p| p.entries.remove(&name))
                {
                    self.remove(&e, &mut out);
                }
            }
            return out;
        };
        let mut old = std::mem::take(&mut self.dirs.get_mut(&dir).unwrap().entries);
        let mut fresh: HashMap<String, Entry> = HashMap::with_capacity(actual.len());
        for r in actual {
            let key = r.name.to_lowercase();
            match old.remove(&key) {
                Some(mut e) if e.descend == r.descend() => {
                    if e.size != r.size
                        || e.mtime != r.mtime
                        || e.name != r.name
                        || e.attrs != r.attrs
                    {
                        e.size = r.size;
                        e.mtime = r.mtime;
                        e.ctime = r.ctime;
                        e.attrs = r.attrs;
                        if e.name != r.name {
                            e.name = r.name.clone();
                            if let Some(n) = self.dirs.get_mut(&e.id) {
                                n.name = r.name.clone();
                            }
                        }
                        out.push(((self.letter, e.id), vec![self.record(&e, dir)]));
                    }
                    fresh.insert(key, e);
                }
                other => {
                    if let Some(gone) = other {
                        self.remove(&gone, &mut out); // same name, different kind (file became folder or back)
                    }
                    let e = self.add(dir, &r);
                    out.push(((self.letter, e.id), vec![self.record(&e, dir)]));
                    let (id, descend) = (e.id, e.descend);
                    fresh.insert(key, e);
                    if descend {
                        self.scan_subtree(id, &mut out);
                    }
                }
            }
        }
        for (_, gone) in old {
            self.remove(&gone, &mut out);
        }
        self.dirs.get_mut(&dir).unwrap().entries = fresh;
        out
    }

    /// Directory that should be re-listed for a change at `rel` (path relative to the drive root): the change's
    /// parent folder, or the deepest existing ancestor if the parent itself is new.
    pub fn dir_for(&self, rel: &str) -> u64 {
        let mut parts: Vec<&str> = rel.split('\\').filter(|p| !p.is_empty()).collect();
        parts.pop(); // the changed item itself
        let mut cur = ROOT_ID;
        for p in parts {
            match self
                .dirs
                .get(&cur)
                .and_then(|n| n.entries.get(&p.to_lowercase()))
            {
                Some(e) if e.descend => cur = e.id,
                _ => break,
            }
        }
        cur
    }

    pub fn contains_dir(&self, id: u64) -> bool {
        self.dirs.contains_key(&id)
    }

    pub fn file_count(&self) -> usize {
        self.dirs.values().map(|d| d.entries.len()).sum()
    }
}

/// Walk drive `letter` (for example `b'E'`). `threads` is the read parallelism: more helps on network shares.
/// Returns the tree (for live updates) and every record. Errors if the drive root cannot be read.
pub fn scan(
    letter: u8,
    threads: usize,
    cancel: &AtomicBool,
    progress: &AtomicU64,
) -> io::Result<(Tree, Vec<OwnedRecord>)> {
    scan_path(
        letter,
        PathBuf::from(format!("{}:\\", letter as char)),
        threads,
        cancel,
        progress,
    )
}

pub fn scan_path(
    letter: u8,
    root: PathBuf,
    threads: usize,
    cancel: &AtomicBool,
    progress: &AtomicU64,
) -> io::Result<(Tree, Vec<OwnedRecord>)> {
    let mut tree = Tree::new(letter, root);
    let root_raws = read_dir_raw(&tree.root)?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads.max(1))
        .build()
        .map_err(io::Error::other)?;
    let mut records = vec![tree.root_record()];
    let mut level: Vec<(u64, Vec<Raw>)> = vec![(ROOT_ID, root_raws)];
    while !level.is_empty() {
        if cancel.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        let mut next: Vec<(u64, PathBuf)> = Vec::new();
        for (dir, raws) in level.drain(..) {
            progress.fetch_add(raws.len() as u64, Ordering::Relaxed);
            for r in raws {
                let e = tree.add(dir, &r);
                records.push(tree.record(&e, dir));
                if e.descend {
                    next.push((e.id, tree.path_of(e.id)));
                }
                tree.dirs
                    .get_mut(&dir)
                    .unwrap()
                    .entries
                    .insert(r.name.to_lowercase(), e);
            }
        }
        level = pool.install(|| {
            next.par_iter()
                .map(|(id, p)| {
                    (
                        *id,
                        if cancel.load(Ordering::Relaxed) {
                            Vec::new()
                        } else {
                            read_dir_raw(p).unwrap_or_default()
                        },
                    )
                })
                .collect()
        });
    }
    Ok((tree, records))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(tag: &str) -> Scratch {
            let p = std::env::temp_dir().join(format!("buster_walk_{tag}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Scratch(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Rebuild the relative path of every record from the records alone, to compare with a real directory walk.
    fn paths_of(recs: &[OwnedRecord]) -> BTreeSet<String> {
        let by_id: HashMap<u64, &OwnedRecord> = recs.iter().map(|r| (r.file_id, r)).collect();
        recs.iter()
            .filter(|r| r.file_id != ROOT_ID)
            .map(|r| {
                let mut parts = vec![r.name.to_lowercase()];
                let mut p = r.parent_id;
                while p != ROOT_ID {
                    let d = by_id[&p];
                    parts.push(d.name.to_lowercase());
                    p = d.parent_id;
                }
                parts.reverse();
                parts.join("\\")
            })
            .collect()
    }

    fn disk_paths(root: &Path) -> BTreeSet<String> {
        fn go(dir: &Path, rel: &str, out: &mut BTreeSet<String>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let name = e.file_name().to_string_lossy().to_lowercase();
                let r = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}\\{name}")
                };
                out.insert(r.clone());
                if e.file_type().unwrap().is_dir() {
                    go(&e.path(), &r, out);
                }
            }
        }
        let mut s = BTreeSet::new();
        go(root, "", &mut s);
        s
    }

    fn apply(state: &mut HashMap<u64, OwnedRecord>, changes: Vec<Change>) {
        for ((_, id), recs) in changes {
            match recs.into_iter().next() {
                Some(r) => state.insert(id, r),
                None => state.remove(&id),
            };
        }
    }

    #[test]
    fn scan_matches_a_real_directory_walk() {
        let s = Scratch::new("scan");
        for d in ["a/b/c", "a/x", "Photos/2024"] {
            fs::create_dir_all(s.0.join(d)).unwrap();
        }
        for f in [
            "a/one.txt",
            "a/b/two.TXT",
            "a/b/c/three.bin",
            "Photos/2024/Beach.JPG",
            "top.md",
        ] {
            fs::write(s.0.join(f), f.as_bytes()).unwrap();
        }
        let (tree, recs) = scan_path(
            b'T',
            s.0.clone(),
            4,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
        )
        .unwrap();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));
        assert_eq!(tree.file_count(), recs.len() - 1);
        let beach = recs.iter().find(|r| r.name == "Beach.JPG").unwrap();
        assert_eq!(
            beach.size,
            "Photos/2024/Beach.JPG".len() as u64,
            "sizes come from the directory listing"
        );
        assert!(recs.iter().find(|r| r.name == "Photos").unwrap().attrs & ATTR_DIR != 0);
    }

    #[test]
    fn resync_reports_adds_removes_renames_and_changes() {
        let s = Scratch::new("resync");
        fs::create_dir_all(s.0.join("d/sub")).unwrap();
        fs::write(s.0.join("d/keep.txt"), "k").unwrap();
        fs::write(s.0.join("d/gone.txt"), "g").unwrap();
        fs::write(s.0.join("d/sub/deep.txt"), "x").unwrap();
        let (mut tree, recs) = scan_path(
            b'T',
            s.0.clone(),
            2,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
        )
        .unwrap();
        let mut state: HashMap<u64, OwnedRecord> =
            recs.into_iter().map(|r| (r.file_id, r)).collect();

        // add a file and a whole new folder with content, delete a file, grow a file
        fs::write(s.0.join("d/new.txt"), "n").unwrap();
        fs::create_dir_all(s.0.join("d/fresh/inner")).unwrap();
        fs::write(s.0.join("d/fresh/inner/leaf.txt"), "leaf").unwrap();
        fs::remove_file(s.0.join("d/gone.txt")).unwrap();
        fs::write(s.0.join("d/keep.txt"), "longer now").unwrap();
        let d = tree.dir_for("d\\new.txt");
        apply(&mut state, tree.resync_dir(d));
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));
        assert_eq!(
            state.values().find(|r| r.name == "keep.txt").unwrap().size,
            10
        );

        // remove a folder with a subtree: every descendant must be reported removed
        fs::remove_dir_all(s.0.join("d/sub")).unwrap();
        apply(&mut state, tree.resync_dir(d));
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));
        assert!(!recs.iter().any(|r| r.name == "deep.txt"));

        // rename a folder: old subtree removed, new one added
        fs::rename(s.0.join("d/fresh"), s.0.join("d/renamed")).unwrap();
        apply(&mut state, tree.resync_dir(d));
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));
        assert!(recs.iter().any(|r| r.name == "leaf.txt"));

        // a file replaced by a folder of the same name
        fs::remove_file(s.0.join("d/new.txt")).unwrap();
        fs::create_dir(s.0.join("d/new.txt")).unwrap();
        apply(&mut state, tree.resync_dir(d));
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));

        // a directory that vanished entirely
        fs::remove_dir_all(s.0.join("d")).unwrap();
        apply(&mut state, tree.resync_dir(d));
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(paths_of(&recs), disk_paths(&s.0));
    }

    #[test]
    fn cancelled_scan_and_unreadable_root_are_errors() {
        let s = Scratch::new("cancel");
        fs::create_dir_all(s.0.join("a/b")).unwrap();
        let cancelled = scan_path(
            b'T',
            s.0.clone(),
            2,
            &AtomicBool::new(true),
            &AtomicU64::new(0),
        );
        assert!(cancelled.is_err());
        let missing = scan_path(
            b'T',
            s.0.join("does-not-exist"),
            2,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
        );
        assert!(missing.is_err());
    }

    #[test]
    fn watcher_delivers_live_changes() {
        use std::sync::{mpsc, Arc};
        let s = Scratch::new("watch");
        fs::create_dir_all(s.0.join("w")).unwrap();
        fs::write(s.0.join("w/existing.txt"), "e").unwrap();
        let (mut tree, recs) = scan_path(
            b'T',
            s.0.clone(),
            2,
            &AtomicBool::new(false),
            &AtomicU64::new(0),
        )
        .unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Vec<Change>>();
        let stop2 = stop.clone();
        let h = std::thread::spawn(move || watch(&mut tree, &stop2, |c, _| drop(tx.send(c))));
        std::thread::sleep(std::time::Duration::from_millis(500));
        fs::write(s.0.join("w/live.txt"), "hello").unwrap();
        fs::create_dir_all(s.0.join("w/newdir")).unwrap();
        fs::write(s.0.join("w/newdir/inner.txt"), "i").unwrap();
        fs::remove_file(s.0.join("w/existing.txt")).unwrap();
        let mut state: HashMap<u64, OwnedRecord> =
            recs.into_iter().map(|r| (r.file_id, r)).collect();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while std::time::Instant::now() < deadline {
            if let Ok(c) = rx.recv_timeout(std::time::Duration::from_millis(300)) {
                apply(&mut state, c);
            }
            let recs: Vec<OwnedRecord> = state.values().cloned().collect();
            if paths_of(&recs) == disk_paths(&s.0) {
                break;
            }
        }
        let recs: Vec<OwnedRecord> = state.values().cloned().collect();
        assert_eq!(
            paths_of(&recs),
            disk_paths(&s.0),
            "watcher kept the tree in sync"
        );
        stop.store(true, Ordering::Relaxed);
        assert!(matches!(h.join().unwrap(), WatchEnd::Stopped));
    }
}
