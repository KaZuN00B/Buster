//! Buster engine: owns the live index. NTFS fixed drives are read from the MFT and kept current from the USN journal;
//! every other drive (exFAT, FAT32, ReFS, USB sticks, optionally network shares) is walked and watched, and appears and
//! disappears as it is plugged in or removed. Reusable by the UI process now and by a service later (ADR D1).

use buster_core::{Builder, ExtStat, Generation, Index, Query};
use buster_ntfs::{JournalState, NtfsError, Volume, WatchEnd};
use buster_walk::{DriveInfo, DriveKind};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Starting,
    /// Not elevated: MFT access impossible. UI must offer "restart as administrator".
    NeedsElevation,
    #[serde(rename_all = "camelCase")]
    Scanning {
        volume: String,
        done: u64,
        total: u64,
        volumes_done: u32,
        volumes_total: u32,
    },
    #[serde(rename_all = "camelCase")]
    Ready {
        records: u64,
        index_mb: f64,
        scan_secs: f64,
        volumes: Vec<String>,
    },
    /// Journal invalid or wrapped, or a drive was added or removed; re-scan in progress.
    Rebaselining {
        reason: String,
    },
    Error {
        message: String,
    },
}

/// One drive as shown in the UI.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VolumeInfo {
    /// `E:`
    pub letter: String,
    pub label: String,
    pub fs: String,
    /// fixed | removable | network
    pub kind: String,
    /// mft | walk
    pub method: String,
    /// pending | scanning | ready | error | off
    pub state: String,
    pub files: u64,
    pub message: String,
}

/// Which drives Buster indexes. Fixed drives are always included unless excluded by letter.
#[derive(Debug, Clone)]
pub struct DriveConfig {
    pub removable: bool,
    pub network: bool,
    /// Drive letters (ASCII, upper case) the user switched off.
    pub excluded: Vec<u8>,
}

impl Default for DriveConfig {
    fn default() -> Self {
        DriveConfig {
            removable: true,
            network: false,
            excluded: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Fixed NTFS: read the MFT.
    Mft,
    /// Everything else that is switched on: walk the folders.
    Walk,
    Off,
}

fn plan(d: &DriveInfo, cfg: &DriveConfig) -> Plan {
    if cfg.excluded.contains(&d.letter) {
        return Plan::Off;
    }
    match d.kind {
        DriveKind::Fixed if d.fs.eq_ignore_ascii_case("NTFS") => Plan::Mft,
        DriveKind::Fixed => Plan::Walk,
        DriveKind::Removable if cfg.removable => Plan::Walk,
        DriveKind::Remote if cfg.network => Plan::Walk,
        _ => Plan::Off,
    }
}

#[derive(Clone, Default)]
struct Runtime {
    state: String,
    files: u64,
    message: String,
}

pub struct Engine {
    index: OnceLock<Arc<Index>>,
    status: Mutex<Status>,
    on_status: Box<dyn Fn(&Status) + Send + Sync>,
    on_change: Box<dyn Fn() + Send + Sync>,
    on_volumes: Box<dyn Fn(&[VolumeInfo]) + Send + Sync>,
    stop: AtomicBool,
    rescan: AtomicBool,
    config: Mutex<DriveConfig>,
    /// Drive letters currently served from the MFT.
    mft: Mutex<Vec<u8>>,
    runtime: Mutex<HashMap<u8, Runtime>>,
    present: Mutex<Vec<DriveInfo>>,
    volumes: Mutex<Vec<VolumeInfo>>,
    /// Running folder-walk sources and their stop flags.
    walkers: Mutex<HashMap<u8, Arc<AtomicBool>>>,
}

impl Engine {
    /// Spawns the background scan/watch thread and returns immediately.
    /// `on_change` fires after every applied change batch (callers should coalesce); `on_volumes` whenever the
    /// list of drives or their state changes.
    pub fn start(
        config: DriveConfig,
        on_status: impl Fn(&Status) + Send + Sync + 'static,
        on_change: impl Fn() + Send + Sync + 'static,
        on_volumes: impl Fn(&[VolumeInfo]) + Send + Sync + 'static,
    ) -> Arc<Engine> {
        let e = Arc::new(Engine {
            index: OnceLock::new(),
            status: Mutex::new(Status::Starting),
            on_status: Box::new(on_status),
            on_change: Box::new(on_change),
            on_volumes: Box::new(on_volumes),
            stop: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            config: Mutex::new(config),
            mft: Mutex::new(Vec::new()),
            runtime: Mutex::new(HashMap::new()),
            present: Mutex::new(Vec::new()),
            volumes: Mutex::new(Vec::new()),
            walkers: Mutex::new(HashMap::new()),
        });
        let e2 = e.clone();
        std::thread::Builder::new()
            .name("buster-engine".into())
            .spawn(move || e2.run())
            .expect("spawn engine");
        e
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn volumes(&self) -> Vec<VolumeInfo> {
        self.volumes.lock().unwrap().clone()
    }

    /// Change which drives are indexed; takes effect within a couple of seconds.
    pub fn set_drive_config(&self, cfg: DriveConfig) {
        *self.config.lock().unwrap() = cfg;
    }

    /// Ask the engine to rebuild the NTFS part of the index now (menu: Re-index).
    pub fn rescan(&self) {
        self.rescan.store(true, Ordering::Relaxed);
    }

    /// File-type catalog of the current index.
    pub fn extension_stats(&self) -> Vec<ExtStat> {
        self.generation()
            .map(|g| g.extension_stats())
            .unwrap_or_default()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for s in self.walkers.lock().unwrap().values() {
            s.store(true, Ordering::Relaxed);
        }
    }

    /// Current searchable generation, None until the first scan finishes.
    pub fn generation(&self) -> Option<Arc<Generation>> {
        self.index.get().map(|i| i.load())
    }

    fn set(&self, s: Status) {
        *self.status.lock().unwrap() = s.clone();
        (self.on_status)(&s);
    }

    fn set_runtime(&self, letter: u8, state: &str, files: u64, message: &str) {
        self.runtime.lock().unwrap().insert(
            letter,
            Runtime {
                state: state.into(),
                files,
                message: message.into(),
            },
        );
        self.refresh_volumes();
    }

    /// Recompute the drive list from what is plugged in and what each drive is doing; notify only on change.
    fn refresh_volumes(&self) {
        let (present, cfg) = (
            self.present.lock().unwrap().clone(),
            self.config.lock().unwrap().clone(),
        );
        let rt = self.runtime.lock().unwrap().clone();
        let list: Vec<VolumeInfo> = present
            .iter()
            .map(|d| {
                let p = plan(d, &cfg);
                let r = rt.get(&d.letter).cloned().unwrap_or_default();
                VolumeInfo {
                    letter: format!("{}:", d.letter as char),
                    label: d.label.clone(),
                    fs: d.fs.clone(),
                    kind: match d.kind {
                        DriveKind::Fixed => "fixed",
                        DriveKind::Removable => "removable",
                        DriveKind::Remote => "network",
                    }
                    .into(),
                    method: if p == Plan::Mft { "mft" } else { "walk" }.into(),
                    state: if p == Plan::Off {
                        "off".into()
                    } else if r.state.is_empty() {
                        "pending".into()
                    } else {
                        r.state
                    },
                    files: if p == Plan::Off { 0 } else { r.files },
                    message: if p == Plan::Off {
                        String::new()
                    } else {
                        r.message
                    },
                }
            })
            .collect();
        let mut cur = self.volumes.lock().unwrap();
        if *cur != list {
            *cur = list.clone();
            drop(cur);
            (self.on_volumes)(&list);
        }
    }

    fn mft_candidates(&self) -> Vec<u8> {
        let cfg = self.config.lock().unwrap().clone();
        let present = buster_walk::drives();
        *self.present.lock().unwrap() = present.clone();
        present
            .iter()
            .filter(|d| plan(d, &cfg) == Plan::Mft)
            .map(|d| d.letter)
            .collect()
    }

    fn run(self: Arc<Self>) {
        let mut first = true;
        loop {
            if !buster_ntfs::is_elevated() {
                self.set(Status::NeedsElevation);
                return;
            }
            let t0 = Instant::now();
            let letters = self.mft_candidates();
            for &l in &letters {
                self.set_runtime(l, "scanning", 0, "");
            }
            let (b, journals, counts) = match self.scan_all(&letters, first) {
                Ok(s) => s,
                Err(NtfsError::NeedsElevation) => {
                    self.set(Status::NeedsElevation);
                    return;
                }
                Err(e) => {
                    self.set(Status::Error {
                        message: e.to_string(),
                    });
                    return;
                }
            };
            let records = b.len() as u64;
            let replace: Vec<u8> = {
                let mut r = self.mft.lock().unwrap().clone();
                r.extend(&letters);
                r
            };
            match self.index.get() {
                Some(i) => i.rebase_builder(b, &replace),
                None => {
                    let _ = self.index.set(Arc::new(Index::new(b.finish())));
                }
            }
            *self.mft.lock().unwrap() = letters.clone();
            for (l, n) in letters.iter().zip(&counts) {
                self.set_runtime(*l, "ready", *n, "");
            }
            let index = self.index.get().unwrap().clone();
            self.set(Status::Ready {
                records,
                index_mb: index.load().heap_bytes() as f64 / 1e6,
                scan_secs: t0.elapsed().as_secs_f64(),
                volumes: letters.iter().map(|&c| format!("{}:", c as char)).collect(),
            });
            (self.on_change)();
            if first {
                first = false;
                let me = self.clone();
                std::thread::Builder::new()
                    .name("buster-drives".into())
                    .spawn(move || me.monitor())
                    .expect("spawn drive monitor");
            }

            // One watcher thread per volume; any invalidation ends them all and triggers a re-baseline.
            let run_stop = Arc::new(AtomicBool::new(false));
            let invalid: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let handles: Vec<_> = letters
                .iter()
                .zip(journals)
                .map(|(&letter, js)| {
                    let (index, run_stop, invalid, me) = (
                        index.clone(),
                        run_stop.clone(),
                        invalid.clone(),
                        self.clone(),
                    );
                    std::thread::spawn(move || {
                        let end = match Volume::open(letter) {
                            Ok(v) => v.watch(js, &run_stop, |changes, _| {
                                index.apply(changes);
                                (me.on_change)();
                            }),
                            Err(e) => WatchEnd::Invalidated(e.to_string()),
                        };
                        if let WatchEnd::Invalidated(why) = end {
                            *invalid.lock().unwrap() = Some(format!("{}: {why}", letter as char));
                            run_stop.store(true, Ordering::Relaxed);
                        }
                    })
                })
                .collect();
            // Mirror the engine-wide stop flag into the per-run flag the watchers observe.
            while !self.stop.load(Ordering::Relaxed)
                && !run_stop.load(Ordering::Relaxed)
                && !self.rescan.load(Ordering::Relaxed)
            {
                std::thread::sleep(Duration::from_millis(200));
            }
            run_stop.store(true, Ordering::Relaxed);
            for h in handles {
                let _ = h.join();
            }
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            let manual = self.rescan.swap(false, Ordering::Relaxed);
            let reason = invalid.lock().unwrap().take().unwrap_or_else(|| {
                if manual {
                    "drives changed or manual re-index".into()
                } else {
                    "watcher stopped".into()
                }
            });
            self.set(Status::Rebaselining { reason });
        }
    }

    /// Scan the MFT of every letter into one Builder (not yet finished, so walked drives can be merged in).
    #[allow(clippy::type_complexity)]
    fn scan_all(
        &self,
        letters: &[u8],
        report: bool,
    ) -> Result<(Builder, Vec<JournalState>, Vec<u64>), NtfsError> {
        let mut b = Builder::with_capacity(1_000_000, 24);
        let (mut journals, mut counts) = (Vec::new(), Vec::new());
        for (n, &letter) in letters.iter().enumerate() {
            let mut vol = Volume::open(letter)?;
            let last = Mutex::new(Instant::now() - Duration::from_secs(1));
            let name = format!("{}:", letter as char);
            let (vt, vn) = (letters.len() as u32, n as u32);
            let before = b.len();
            let j = vol.scan(&mut b, &|done, total| {
                if !report {
                    return;
                }
                let mut l = last.lock().unwrap();
                if l.elapsed() > Duration::from_millis(100) {
                    *l = Instant::now();
                    self.set(Status::Scanning {
                        volume: name.clone(),
                        done,
                        total,
                        volumes_done: vn,
                        volumes_total: vt,
                    });
                }
            })?;
            journals.push(j);
            counts.push((b.len() - before) as u64);
        }
        Ok((b, journals, counts))
    }

    /// Every couple of seconds: notice drives that appeared or vanished, start and stop folder walkers, and ask for an
    /// NTFS rescan when the set of fixed NTFS drives changed.
    fn monitor(self: Arc<Self>) {
        loop {
            for _ in 0..10 {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let cfg = self.config.lock().unwrap().clone();
            let present = buster_walk::drives();
            *self.present.lock().unwrap() = present.clone();

            let mut want_mft: Vec<u8> = present
                .iter()
                .filter(|d| plan(d, &cfg) == Plan::Mft)
                .map(|d| d.letter)
                .collect();
            let mut have_mft = self.mft.lock().unwrap().clone();
            want_mft.sort_unstable();
            have_mft.sort_unstable();
            if want_mft != have_mft && !self.rescan.load(Ordering::Relaxed) {
                self.rescan.store(true, Ordering::Relaxed);
            }

            let desired: Vec<&DriveInfo> = present
                .iter()
                .filter(|d| plan(d, &cfg) == Plan::Walk)
                .collect();
            {
                let mut w = self.walkers.lock().unwrap();
                for d in &desired {
                    if !w.contains_key(&d.letter) {
                        let stop = Arc::new(AtomicBool::new(false));
                        w.insert(d.letter, stop.clone());
                        let (me, d) = (self.clone(), (*d).clone());
                        std::thread::Builder::new()
                            .name(format!("buster-walk-{}", d.letter as char))
                            .spawn(move || me.walk_source(d, stop))
                            .expect("spawn walker");
                    }
                }
                for (l, stop) in w.iter() {
                    if !desired.iter().any(|d| d.letter == *l) {
                        stop.store(true, Ordering::Relaxed); // unplugged or switched off: the walker removes its files
                    }
                }
            }
            self.refresh_volumes();
        }
    }

    /// Lifetime of one walked drive: scan, put it in the index, watch it, and remove it when it goes away.
    fn walk_source(self: Arc<Self>, d: DriveInfo, stop: Arc<AtomicBool>) {
        let letter = d.letter;
        let threads = match d.kind {
            DriveKind::Remote => 16,
            DriveKind::Removable => 4,
            DriveKind::Fixed => 8,
        };
        let Some(index) = self.index.get().cloned() else {
            self.walkers.lock().unwrap().remove(&letter);
            return;
        };
        'life: while !stop.load(Ordering::Relaxed) {
            self.set_runtime(letter, "scanning", 0, "");
            let (progress, done) = (AtomicU64::new(0), AtomicBool::new(false));
            let scanned = std::thread::scope(|sc| {
                sc.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        self.set_runtime(letter, "scanning", progress.load(Ordering::Relaxed), "");
                        std::thread::sleep(Duration::from_millis(400));
                    }
                });
                let r = buster_walk::scan(letter, threads, &stop, &progress);
                done.store(true, Ordering::Relaxed);
                r
            });
            let (mut tree, records) = match scanned {
                Ok(x) => x,
                Err(e) => {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    self.set_runtime(
                        letter,
                        "error",
                        0,
                        &format!("Could not read the drive: {e}"),
                    );
                    for _ in 0..50 {
                        if stop.load(Ordering::Relaxed) {
                            break 'life;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                    continue; // retry: the share may come back, the stick may be re-seated
                }
            };
            index.replace_volume(letter, records);
            self.set_runtime(letter, "ready", tree.file_count() as u64 + 1, "");
            (self.on_change)();
            let end = buster_walk::watch(&mut tree, &stop, |changes, count| {
                index.apply(changes);
                self.set_runtime(letter, "ready", count as u64 + 1, "");
                (self.on_change)();
            });
            match end {
                buster_walk::WatchEnd::Stopped => break,
                buster_walk::WatchEnd::Overflow => continue, // changes were lost: walk the drive again
                buster_walk::WatchEnd::Gone(msg) => {
                    self.set_runtime(letter, "error", 0, &msg);
                    break;
                }
            }
        }
        index.replace_volume(letter, Vec::new());
        self.runtime.lock().unwrap().remove(&letter);
        self.walkers.lock().unwrap().remove(&letter);
        self.refresh_volumes();
        (self.on_change)();
    }
}

// ---------------------------------------------------------------- search sessions

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortKey {
    None,
    Name,
    Path,
    Size,
    Modified,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub name: String,
    pub path: String,
    pub size: u64,
    /// Unix milliseconds, 0 if unknown.
    pub modified: i64,
    pub is_dir: bool,
    /// `buster_core::kind` code, for icons.
    pub kind: u8,
}

const SORT_CAP: usize = 1_000_000;

/// Type, size and date restrictions on top of the text query.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Filters {
    /// Bitmask of built-in kinds, 0 = any.
    pub kinds: u16,
    /// Extra extensions (custom file types).
    pub exts: Vec<String>,
    pub min_size: Option<u64>,
    pub max_size: Option<u64>,
    /// Modified-time bounds in Unix milliseconds.
    pub after_ms: Option<i64>,
    pub before_ms: Option<i64>,
}

fn unix_ms_to_filetime(ms: i64) -> u64 {
    ((ms + 11_644_473_600_000).max(0) as u64).saturating_mul(10_000)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Matches in index order, extended on demand.
    Scan,
    /// Term-less query in name order from the precomputed permutation.
    Listing,
    /// Size or date order: every match is known, ordered lazily with a partial sort (top-K).
    TopK,
    /// Name or path order with text terms: sorted in full.
    FullSort,
}

pub struct Session {
    gen: Arc<Generation>,
    q: Query,
    key: SortKey,
    desc: bool,
    ids: Vec<u32>,
    /// `ids` holds every match.
    complete: bool,
    mode: Mode,
    /// TopK: the first `sorted_upto` ids are in final order.
    sorted_upto: usize,
}

/// Windows FILETIME to Unix milliseconds (0 stays 0).
pub fn filetime_to_unix_ms(ft: u64) -> i64 {
    if ft == 0 {
        0
    } else {
        (ft / 10_000) as i64 - 11_644_473_600_000
    }
}

impl Session {
    pub fn new(
        gen: Arc<Generation>,
        query: &str,
        f: &Filters,
        key: SortKey,
        desc: bool,
        first_page: usize,
    ) -> Session {
        let q = Query::parse(query)
            .with_kinds(f.kinds)
            .with_exts(&f.exts)
            .with_size_range(f.min_size, f.max_size)
            .with_modified_range(
                f.after_ms.map(unix_ms_to_filetime),
                f.before_ms.map(unix_ms_to_filetime),
            );
        let mode = match key {
            SortKey::None | SortKey::Name if q.is_listing() => Mode::Listing,
            SortKey::None => Mode::Scan,
            SortKey::Size | SortKey::Modified => Mode::TopK,
            SortKey::Name | SortKey::Path => Mode::FullSort,
        };
        let mut s = Session {
            gen,
            q,
            key,
            desc,
            ids: Vec::new(),
            complete: false,
            mode,
            sorted_upto: 0,
        };
        match mode {
            Mode::Scan | Mode::Listing => s.fill(first_page),
            Mode::TopK => {
                s.ids = s.gen.search_first(&s.q, usize::MAX);
                s.complete = true;
                s.ensure_sorted(first_page);
            }
            Mode::FullSort => {
                s.ids = s.gen.search_first(&s.q, SORT_CAP);
                s.complete = s.ids.len() < SORT_CAP;
                s.sort_all();
            }
        }
        s
    }

    fn fill(&mut self, upto: usize) {
        if self.complete || self.ids.len() >= upto {
            return;
        }
        let want = upto.max(self.ids.len() * 2).max(256);
        self.ids = if self.mode == Mode::Listing {
            self.gen
                .list_by_name(&self.q, self.key == SortKey::Name && self.desc, want)
        } else {
            self.gen.search_first(&self.q, want)
        };
        self.complete = self.ids.len() < want;
    }

    fn sort_all(&mut self) {
        let g = &self.gen;
        match self.key {
            SortKey::Name => self.ids.sort_by_cached_key(|&i| g.name(i).to_lowercase()),
            SortKey::Path => self.ids.sort_by_cached_key(|&i| g.path(i).to_lowercase()),
            _ => {}
        }
        if self.desc {
            self.ids.reverse();
        }
    }

    /// TopK mode: make sure the first `upto` ids are in final order. Each step is O(n) selection plus a sort of
    /// only the newly exposed slice, so "largest 100 of 1.4M files" never sorts the whole list.
    fn ensure_sorted(&mut self, upto: usize) {
        let len = self.ids.len();
        if self.mode != Mode::TopK || self.sorted_upto >= upto.min(len) {
            return;
        }
        let k = upto.max(self.sorted_upto * 2).max(512).min(len);
        let (g, key, desc) = (&self.gen, self.key, self.desc);
        let value = |id: u32| {
            if key == SortKey::Size {
                g.size(id)
            } else {
                g.mtime(id)
            }
        };
        let cmp = |a: &u32, b: &u32| {
            let o = value(*a).cmp(&value(*b));
            (if desc { o.reverse() } else { o }).then(a.cmp(b))
        };
        let rest = &mut self.ids[self.sorted_upto..];
        let n = k - self.sorted_upto;
        if n < rest.len() {
            rest.select_nth_unstable_by(n - 1, cmp);
        }
        rest[..n].sort_unstable_by(cmp);
        self.sorted_upto = k;
    }

    /// Matches known so far, and whether that is the exact total.
    pub fn known(&self) -> (usize, bool) {
        (self.ids.len(), self.complete)
    }

    /// Closure computing the exact total on another thread.
    pub fn count_job(&self) -> impl FnOnce() -> usize + Send + 'static {
        let (g, q) = (self.gen.clone(), self.q.clone());
        move || g.search_count(&q)
    }

    pub fn rows(&mut self, offset: usize, limit: usize) -> Vec<Row> {
        self.fill(offset + limit);
        self.ensure_sorted(offset + limit);
        let g = &self.gen;
        self.ids
            .iter()
            .skip(offset)
            .take(limit)
            .map(|&i| Row {
                name: g.name(i).to_string(),
                path: g.path(i),
                size: g.size(i),
                modified: filetime_to_unix_ms(g.mtime(i)),
                is_dir: g.is_dir(i),
                kind: g.kind(i),
            })
            .collect()
    }

    /// Path and directory flag of the row at `pos`.
    pub fn item_at(&mut self, pos: usize) -> Option<(String, bool)> {
        self.fill(pos + 1);
        self.ensure_sorted(pos + 1);
        self.ids
            .get(pos)
            .map(|&i| (self.gen.path(i), self.gen.is_dir(i)))
    }

    /// Full path of the row at `pos`, if it exists in this session.
    pub fn path_at(&mut self, pos: usize) -> Option<String> {
        self.item_at(pos).map(|(p, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buster_core::{Builder, FileRecord, Index};

    fn index(n: u64) -> Arc<Generation> {
        let mut b = Builder::default();
        b.push(&FileRecord {
            volume: b'C',
            file_id: 5,
            parent_id: 5,
            name: ".",
            size: 0,
            mtime: 0,
            ctime: 0,
            attrs: 0x10,
        });
        for i in 0..n {
            let name = format!("file{i}.dat");
            // pseudo-random but deterministic sizes and times, with ties
            let (size, mtime) = ((i * 7919) % 1000 + 1, 1_000_000 + (i * 104_729) % 5000);
            b.push(&FileRecord {
                volume: b'C',
                file_id: 100 + i,
                parent_id: 5,
                name: &name,
                size,
                mtime,
                ctime: 0,
                attrs: 0,
            });
        }
        Index::new(b.finish()).load()
    }

    #[test]
    fn top_k_matches_a_full_sort_and_pages_consistently() {
        let g = index(3000);
        let all = |key, desc| -> Vec<u64> {
            let only_files = Filters {
                min_size: Some(1),
                ..Default::default()
            };
            let mut s = Session::new(g.clone(), "", &only_files, key, desc, 10);
            let mut out = Vec::new();
            for off in (0..3000).step_by(700) {
                out.extend(s.rows(off, 700).iter().map(|r| {
                    if key == SortKey::Size {
                        r.size
                    } else {
                        r.modified as u64
                    }
                }));
            }
            out.truncate(3000);
            out
        };
        let mut want: Vec<u64> = (0..3000u64).map(|i| (i * 7919) % 1000 + 1).collect();
        want.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(all(SortKey::Size, true), want, "largest first, all pages");
        want.reverse();
        assert_eq!(all(SortKey::Size, false), want, "smallest first");
        let m = all(SortKey::Modified, true);
        assert!(m.windows(2).all(|w| w[0] >= w[1]));
        // first page alone must not require sorting everything yet still be exact
        let mut s = Session::new(g.clone(), "", &Filters::default(), SortKey::Size, true, 5);
        assert_eq!(
            s.rows(0, 5).iter().map(|r| r.size).collect::<Vec<_>>(),
            vec![1000, 1000, 1000, 999, 999]
        );
    }

    #[test]
    fn filters_apply_to_sessions() {
        let g = index(500);
        let f = Filters {
            min_size: Some(900),
            ..Default::default()
        };
        let mut s = Session::new(g.clone(), "", &f, SortKey::None, false, 1000);
        let rows = s.rows(0, 1000);
        assert!(!rows.is_empty() && rows.iter().all(|r| r.size >= 900 && !r.is_dir));
        let after = Filters {
            after_ms: Some(0),
            before_ms: Some(1),
            ..Default::default()
        };
        let mut none = Session::new(g, "file", &after, SortKey::None, false, 10);
        assert!(none.rows(0, 10).is_empty(), "no file was modified in 1970");
    }
}
