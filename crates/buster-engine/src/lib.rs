//! Buster engine: owns the live index, scans NTFS volumes, keeps them current from the USN journal.
//! Reusable by the UI process now and by the `buster-indexd` service later (ADR D1).

use buster_core::{Builder, ExtStat, Generation, Index, Query, Snapshot};
use buster_ntfs::{JournalState, NtfsError, Volume, WatchEnd};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// Journal invalid or wrapped; full re-scan in progress.
    Rebaselining {
        reason: String,
    },
    Error {
        message: String,
    },
}

pub struct Engine {
    index: OnceLock<Arc<Index>>,
    status: Mutex<Status>,
    on_status: Box<dyn Fn(&Status) + Send + Sync>,
    on_change: Box<dyn Fn() + Send + Sync>,
    stop: AtomicBool,
    rescan: AtomicBool,
}

impl Engine {
    /// Spawns the background scan/watch thread and returns immediately.
    /// `on_change` fires after every applied journal batch (callers should coalesce).
    pub fn start(
        on_status: impl Fn(&Status) + Send + Sync + 'static,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Arc<Engine> {
        let e = Arc::new(Engine {
            index: OnceLock::new(),
            status: Mutex::new(Status::Starting),
            on_status: Box::new(on_status),
            on_change: Box::new(on_change),
            stop: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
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

    /// Ask the engine to rebuild the whole index now (menu: Re-index).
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
    }

    /// Current searchable generation, None until the first scan finishes.
    pub fn generation(&self) -> Option<Arc<Generation>> {
        self.index.get().map(|i| i.load())
    }

    fn set(&self, s: Status) {
        *self.status.lock().unwrap() = s.clone();
        (self.on_status)(&s);
    }

    fn run(self: Arc<Self>) {
        loop {
            if !buster_ntfs::is_elevated() {
                self.set(Status::NeedsElevation);
                return;
            }
            let t0 = Instant::now();
            let letters = buster_ntfs::ntfs_volumes();
            if letters.is_empty() {
                self.set(Status::Error {
                    message: "No fixed NTFS volumes found".into(),
                });
                return;
            }
            let (snap, journals) = match self.scan_all(&letters) {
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
            let records = snap.len() as u64;
            let mb = snap.heap_bytes() as f64 / 1e6;
            match self.index.get() {
                Some(i) => i.rebase(snap),
                None => {
                    let _ = self.index.set(Arc::new(Index::new(snap)));
                }
            }
            let index = self.index.get().unwrap().clone();
            self.set(Status::Ready {
                records,
                index_mb: mb,
                scan_secs: t0.elapsed().as_secs_f64(),
                volumes: letters.iter().map(|&c| format!("{}:", c as char)).collect(),
            });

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
                    "manual re-index".into()
                } else {
                    "watcher stopped".into()
                }
            });
            self.set(Status::Rebaselining { reason });
        }
    }

    fn scan_all(&self, letters: &[u8]) -> Result<(Snapshot, Vec<JournalState>), NtfsError> {
        let mut b = Builder::with_capacity(1_000_000, 24);
        let mut journals = Vec::new();
        for (n, &letter) in letters.iter().enumerate() {
            let mut vol = Volume::open(letter)?;
            let last = Mutex::new(Instant::now() - Duration::from_secs(1));
            let name = format!("{}:", letter as char);
            let (vt, vn) = (letters.len() as u32, n as u32);
            let j = vol.scan(&mut b, &|done, total| {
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
        }
        Ok((b.finish(), journals))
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

pub struct Session {
    gen: Arc<Generation>,
    q: Query,
    key: SortKey,
    desc: bool,
    ids: Vec<u32>,
    /// `ids` holds every match (sorted sessions, or unsorted ones that reached the end of the index).
    complete: bool,
    /// Term-less query shown in name order via the precomputed permutation (instant at any size).
    listing: bool,
}

fn filetime_to_unix_ms(ft: u64) -> i64 {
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
        kinds: u16,
        exts: &[String],
        key: SortKey,
        desc: bool,
        first_page: usize,
    ) -> Session {
        let q = Query::parse(query).with_kinds(kinds).with_exts(exts);
        let listing = q.is_listing() && matches!(key, SortKey::None | SortKey::Name);
        let mut s = Session {
            gen,
            q,
            key,
            desc,
            ids: Vec::new(),
            complete: false,
            listing,
        };
        if key == SortKey::None || listing {
            s.fill(first_page);
        } else {
            s.ids = s.gen.search_first(&s.q, SORT_CAP);
            s.complete = s.ids.len() < SORT_CAP;
            s.sort();
        }
        s
    }

    fn fill(&mut self, upto: usize) {
        if self.complete || self.ids.len() >= upto {
            return;
        }
        let want = upto.max(self.ids.len() * 2).max(256);
        self.ids = if self.listing {
            self.gen
                .list_by_name(&self.q, self.key == SortKey::Name && self.desc, want)
        } else {
            self.gen.search_first(&self.q, want)
        };
        self.complete = self.ids.len() < want;
    }

    fn sort(&mut self) {
        let g = &self.gen;
        match self.key {
            SortKey::None => {}
            SortKey::Name => self.ids.sort_by_cached_key(|&i| g.name(i).to_lowercase()),
            SortKey::Path => self.ids.sort_by_cached_key(|&i| g.path(i).to_lowercase()),
            SortKey::Size => self.ids.sort_by_key(|&i| g.size(i)),
            SortKey::Modified => self.ids.sort_by_key(|&i| g.mtime(i)),
        }
        if self.desc {
            self.ids.reverse();
        }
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
        self.ids
            .get(pos)
            .map(|&i| (self.gen.path(i), self.gen.is_dir(i)))
    }

    /// Full path of the row at `pos`, if it exists in this session.
    pub fn path_at(&mut self, pos: usize) -> Option<String> {
        self.fill(pos + 1);
        self.ids.get(pos).map(|&i| self.gen.path(i))
    }
}
