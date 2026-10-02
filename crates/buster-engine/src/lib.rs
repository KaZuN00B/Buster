//! Buster engine: owns the live index. NTFS fixed drives are read from the MFT and kept current from the USN journal;
//! every other drive (exFAT, FAT32, ReFS, USB sticks, optionally network shares) is walked and watched, and appears
//! and disappears as it is plugged in or removed. The index is saved to disk, so a later start shows every file at
//! once and only replays what changed (journal) or re-walks the drive in the background. Reusable by the UI process
//! now and by a service later (ADR D1).

mod cache;
mod content;

pub use buster_core::Facets;
use buster_core::{Builder, Change, ExtStat, Generation, Index, Query, ScopeRules, ScopeState};
use buster_ntfs::{JournalState, NtfsError, Source, WatchEnd};
use buster_walk::{DriveInfo, DriveKind};
pub use content::{
    read_preview, ContentJob, ContentOptions, Hit, Progress, MAX_BYTES, NOT_LOCAL, PREVIEW_BYTES,
};
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// One line of the activity log.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Unix milliseconds.
    pub at_ms: i64,
    pub text: String,
}

const LOG_CAP: usize = 200;

/// The answer to "why is this file not found?".
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Explain {
    /// indexed | skipped | missing | pending | unknown | invalid
    pub state: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Status {
    Starting,
    /// First run: waiting for the user to choose what to index.
    Setup,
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
        /// The index came from the saved copy and was brought up to date, instead of scanning from scratch.
        from_cache: bool,
    },
    /// Journal invalid or wrapped, or a drive or the scope changed; re-scan in progress.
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

pub struct EngineOptions {
    pub drives: DriveConfig,
    pub rules: ScopeRules,
    /// Where the saved index lives; None disables saving (tests).
    pub cache_path: Option<PathBuf>,
    /// Cache files from another version are ignored.
    pub app_version: String,
    /// Do not scan until `begin` is called (first-run setup).
    pub wait_for_setup: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Plan {
    /// Fixed NTFS: read the MFT.
    Mft,
    /// Everything else that is switched on: walk the folders.
    Walk,
    Off,
}

fn plan(d: &DriveInfo, cfg: &DriveConfig, rules: &ScopeRules) -> Plan {
    if cfg.excluded.contains(&d.letter) {
        return Plan::Off;
    }
    let inc = rules.include_volumes();
    if !inc.is_empty() && !inc.contains(&d.letter.to_ascii_uppercase()) {
        return Plan::Off; // "only these folders" and none of them is on this drive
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

/// What a valid saved index contributes at start.
struct CacheHit {
    snapshot: buster_core::Snapshot,
    scope: ScopeState,
    /// NTFS volumes whose journal can be replayed from the saved cursor.
    resume: HashMap<u8, JournalState>,
}

pub struct Engine {
    index: OnceLock<Arc<Index>>,
    status: Mutex<Status>,
    on_status: Box<dyn Fn(&Status) + Send + Sync>,
    on_change: Box<dyn Fn() + Send + Sync>,
    on_volumes: Box<dyn Fn(&[VolumeInfo]) + Send + Sync>,
    stop: AtomicBool,
    rescan: AtomicBool,
    waiting: AtomicBool,
    config: Mutex<DriveConfig>,
    rules: Mutex<ScopeRules>,
    scope: Mutex<ScopeState>,
    cache_path: Option<PathBuf>,
    app_version: String,
    /// Drive letters currently served from the MFT.
    mft: Mutex<Vec<u8>>,
    cursors: Mutex<HashMap<u8, JournalState>>,
    serials: Mutex<HashMap<u8, u64>>,
    runtime: Mutex<HashMap<u8, Runtime>>,
    present: Mutex<Vec<DriveInfo>>,
    volumes: Mutex<Vec<VolumeInfo>>,
    /// Running folder-walk sources and their stop flags.
    walkers: Mutex<HashMap<u8, Arc<AtomicBool>>>,
    /// Something changed since the index was last saved.
    dirty: AtomicBool,
    force_save: AtomicBool,
    saving: Mutex<()>,
    log: Mutex<VecDeque<LogEntry>>,
    /// The user paused live updates: changes wait where they are until resumed.
    paused: AtomicBool,
}

impl Engine {
    /// Spawns the background scan/watch thread and returns immediately.
    /// `on_change` fires after every applied change batch (callers should coalesce); `on_volumes` whenever the
    /// list of drives or their state changes.
    pub fn start(
        opts: EngineOptions,
        on_status: impl Fn(&Status) + Send + Sync + 'static,
        on_change: impl Fn() + Send + Sync + 'static,
        on_volumes: impl Fn(&[VolumeInfo]) + Send + Sync + 'static,
    ) -> Arc<Engine> {
        let scope = ScopeState::new(&opts.rules);
        let e = Arc::new(Engine {
            index: OnceLock::new(),
            status: Mutex::new(Status::Starting),
            on_status: Box::new(on_status),
            on_change: Box::new(on_change),
            on_volumes: Box::new(on_volumes),
            stop: AtomicBool::new(false),
            rescan: AtomicBool::new(false),
            waiting: AtomicBool::new(opts.wait_for_setup),
            config: Mutex::new(opts.drives),
            rules: Mutex::new(opts.rules),
            scope: Mutex::new(scope),
            cache_path: opts.cache_path,
            app_version: opts.app_version,
            mft: Mutex::new(Vec::new()),
            cursors: Mutex::new(HashMap::new()),
            serials: Mutex::new(HashMap::new()),
            runtime: Mutex::new(HashMap::new()),
            present: Mutex::new(Vec::new()),
            volumes: Mutex::new(Vec::new()),
            walkers: Mutex::new(HashMap::new()),
            dirty: AtomicBool::new(false),
            force_save: AtomicBool::new(false),
            saving: Mutex::new(()),
            log: Mutex::new(VecDeque::new()),
            paused: AtomicBool::new(false),
        });
        let e2 = e.clone();
        std::thread::Builder::new()
            .name("buster-engine".into())
            .spawn(move || e2.run())
            .expect("spawn engine");
        e
    }

    /// First-run setup finished: use these choices and start indexing.
    pub fn begin(&self, drives: DriveConfig, rules: ScopeRules) {
        self.note("Setup finished; indexing started");
        self.set_drive_config(drives);
        *self.scope.lock().unwrap() = ScopeState::new(&rules);
        *self.rules.lock().unwrap() = rules;
        self.waiting.store(false, Ordering::Relaxed);
    }

    /// The latest events, oldest first: scans, saves, drives, rule changes.
    pub fn activity(&self) -> Vec<LogEntry> {
        self.log.lock().unwrap().iter().cloned().collect()
    }

    fn note(&self, text: impl Into<String>) {
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64);
        let mut log = self.log.lock().unwrap();
        if log.len() == LOG_CAP {
            log.pop_front();
        }
        log.push_back(LogEntry {
            at_ms,
            text: text.into(),
        });
    }

    /// Pause or resume live updates (a game, a build, a battery). Nothing is lost: the drive journals and folder
    /// watchers keep the changes, and they are read in when updates resume.
    pub fn set_paused(&self, paused: bool) {
        if self.paused.swap(paused, Ordering::Relaxed) != paused {
            self.note(if paused {
                "Live updates paused"
            } else {
                "Live updates resumed"
            });
        }
    }

    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Blocks a watcher callback while paused; gives up when the engine stops, `also_stop` is set or a rescan is asked.
    fn hold(&self, also_stop: &AtomicBool) {
        while self.paused.load(Ordering::Relaxed)
            && !self.stop.load(Ordering::Relaxed)
            && !also_stop.load(Ordering::Relaxed)
            && !self.rescan.load(Ordering::Relaxed)
        {
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// Why `path` can or cannot be found, in plain words.
    pub fn explain(&self, path: &str) -> Explain {
        let say = |state: &str, message: String| Explain {
            state: state.into(),
            message,
        };
        let p = path.trim().trim_matches('"').replace('/', "\\");
        let b = p.as_bytes();
        if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' {
            return say(
                "invalid",
                "Type a full path, such as C:\\Users\\me\\notes.txt.".into(),
            );
        }
        let letter = b[0].to_ascii_uppercase();
        let name = format!("{}:", letter as char);
        let present = self.present.lock().unwrap().clone();
        let Some(d) = present
            .iter()
            .find(|d| d.letter.to_ascii_uppercase() == letter)
        else {
            return say("missing", format!("Drive {name} is not connected."));
        };
        let (cfg, rules) = (
            self.config.lock().unwrap().clone(),
            self.rules.lock().unwrap().clone(),
        );
        if plan(d, &cfg, &rules) == Plan::Off {
            return say(
                "skipped",
                format!("Drive {name} is not indexed. Switch it on in Settings, Indexing."),
            );
        }
        let meta = std::fs::metadata(&p);
        let on_disk = meta.is_ok();
        if let Some(why) = rules.why_skipped(&p, meta.map_or(false, |m| m.is_dir())) {
            return say(
                "skipped",
                format!("Not indexed: {why}. Change this in Settings, Indexing."),
            );
        }
        let Some(g) = self.generation() else {
            return say(
                "pending",
                "Buster is still starting; the index is not ready yet.".into(),
            );
        };
        let drive_state = self
            .runtime
            .lock()
            .unwrap()
            .get(&letter)
            .map(|r| r.state.clone());
        if g.find_path(&p).is_some() {
            return if on_disk {
                say("indexed", "It is in the index. If a search does not show it, a filter or the Hide hidden setting is hiding it.".into())
            } else {
                say("missing", "It is in the index but no longer on the disk; the removal has not been read yet.".into())
            };
        }
        if !on_disk {
            return say(
                "missing",
                "There is no such file or folder on the disk.".into(),
            );
        }
        if matches!(drive_state.as_deref(), Some("scanning" | "pending")) {
            return say(
                "pending",
                format!("Drive {name} is still being scanned; it will appear when the scan ends."),
            );
        }
        if self.paused() {
            return say(
                "pending",
                "Live updates are paused; a new file appears when you resume.".into(),
            );
        }
        say("unknown", "It is on the disk and no rule leaves it out, but it is not in the index. Re-index (Ctrl+R) to rebuild it, and tell us if it stays missing.".into())
    }

    /// The folders that hold the most files, for the "what takes space in my index" map.
    pub fn folder_weights(&self, top: usize) -> Vec<(String, usize)> {
        self.generation()
            .map(|g| g.folder_weights(top))
            .unwrap_or_default()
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

    /// Change which folders are indexed. Everything is scanned again under the new rules.
    pub fn set_rules(&self, rules: ScopeRules) {
        if *self.rules.lock().unwrap() == rules {
            return;
        }
        *self.scope.lock().unwrap() = ScopeState::new(&rules);
        *self.rules.lock().unwrap() = rules;
        self.note("Folder rules changed; indexing again");
        for s in self.walkers.lock().unwrap().values() {
            s.store(true, Ordering::Relaxed); // walkers remove their files and are restarted by the drive monitor
        }
        self.rescan();
    }

    /// Ask the engine to rebuild the NTFS part of the index now (menu: Re-index).
    pub fn rescan(&self) {
        self.note("Re-index asked for");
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

    /// Stop everything and save the index (call once when the program exits; takes about a second).
    pub fn shutdown(&self) {
        self.stop();
        self.save_cache();
    }

    /// Current searchable generation, None until the first scan finishes.
    pub fn generation(&self) -> Option<Arc<Generation>> {
        self.index.get().map(|i| i.load())
    }

    fn set(&self, s: Status) {
        *self.status.lock().unwrap() = s.clone();
        (self.on_status)(&s);
    }

    fn changed(&self) {
        self.dirty.store(true, Ordering::Relaxed);
        (self.on_change)();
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
        let (present, cfg, rules) = (
            self.present.lock().unwrap().clone(),
            self.config.lock().unwrap().clone(),
            self.rules.lock().unwrap().clone(),
        );
        let rt = self.runtime.lock().unwrap().clone();
        let list: Vec<VolumeInfo> = present
            .iter()
            .map(|d| {
                let p = plan(d, &cfg, &rules);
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
        let rules = self.rules.lock().unwrap().clone();
        let present = buster_walk::drives();
        *self.present.lock().unwrap() = present.clone();
        present
            .iter()
            .filter(|d| plan(d, &cfg, &rules) == Plan::Mft)
            .map(|d| d.letter)
            .collect()
    }

    fn scoped_rules(&self) -> Option<ScopeRules> {
        let r = self.rules.lock().unwrap().clone();
        (!r.is_default()).then_some(r)
    }

    /// Drop changes that fall outside the folders the user chose to index.
    fn filter(&self, changes: Vec<Change>) -> Vec<Change> {
        if self.rules.lock().unwrap().is_default() {
            return changes;
        }
        self.scope.lock().unwrap().filter_changes(changes)
    }

    // ------------------------------------------------------------------ saved index

    fn try_load_cache(&self, rules: &ScopeRules, letters: &[u8]) -> Option<CacheHit> {
        let path = self.cache_path.as_ref()?;
        let loaded = cache::load(path, &self.app_version, rules).ok()?;
        let (cfg, present) = (
            self.config.lock().unwrap().clone(),
            self.present.lock().unwrap().clone(),
        );
        let (mut resume, mut keep_walked, mut keep_mft) = (HashMap::new(), Vec::new(), Vec::new());
        for cv in &loaded.header.volumes {
            match cv.method.as_str() {
                "mft" if letters.contains(&cv.letter) => {
                    let state = JournalState {
                        journal_id: cv.journal_id,
                        next_usn: cv.next_usn,
                    };
                    let ok = Source::open(cv.letter)
                        .map(|v| v.serial() == cv.serial && v.can_resume(&state))
                        .unwrap_or(false);
                    if ok {
                        resume.insert(cv.letter, state);
                        keep_mft.push(cv.letter);
                        self.serials.lock().unwrap().insert(cv.letter, cv.serial);
                    }
                }
                "walk" => {
                    let same = present.iter().any(|d| {
                        d.letter == cv.letter
                            && plan(d, &cfg, rules) == Plan::Walk
                            && d.serial as u64 == cv.serial
                    });
                    if same {
                        keep_walked.push(cv.letter);
                    }
                }
                _ => {}
            }
        }
        let all: Vec<u8> = loaded.header.volumes.iter().map(|v| v.letter).collect();
        let drop: Vec<u8> = all
            .iter()
            .copied()
            .filter(|l| !keep_mft.contains(l) && !keep_walked.contains(l))
            .collect();
        let mut scope = loaded.scope;
        for &l in &drop {
            scope.forget(l);
        }
        let snapshot = if drop.is_empty() {
            loaded.snapshot
        } else {
            Index::new(loaded.snapshot).load().rebuild_with(&drop, &[])
        };
        Some(CacheHit {
            snapshot,
            scope,
            resume,
        })
    }

    /// Save the live index and the journal cursors that go with it. The cursors are read *before* the snapshot is
    /// taken, so the saved data is never older than its cursor: replaying a little extra is harmless, missing
    /// changes is not.
    pub fn save_cache(&self) {
        let (Some(path), Some(index)) = (self.cache_path.as_ref(), self.index.get()) else {
            return;
        };
        let _one_at_a_time = self.saving.lock().unwrap();
        let cursors = self.cursors.lock().unwrap().clone();
        let serials = self.serials.lock().unwrap().clone();
        let mft = self.mft.lock().unwrap().clone();
        let present = self.present.lock().unwrap().clone();
        let ready_walked: Vec<u8> = {
            let rt = self.runtime.lock().unwrap();
            let w = self.walkers.lock().unwrap();
            w.keys()
                .copied()
                .filter(|l| rt.get(l).is_some_and(|r| r.state == "ready"))
                .collect()
        };
        let mut volumes = Vec::new();
        for l in mft {
            if let (Some(c), Some(s)) = (cursors.get(&l), serials.get(&l)) {
                volumes.push(cache::CachedVolume {
                    letter: l,
                    method: "mft".into(),
                    serial: *s,
                    journal_id: c.journal_id,
                    next_usn: c.next_usn,
                });
            }
        }
        for l in ready_walked {
            if let Some(d) = present.iter().find(|d| d.letter == l) {
                volumes.push(cache::CachedVolume {
                    letter: l,
                    method: "walk".into(),
                    serial: d.serial as u64,
                    journal_id: 0,
                    next_usn: 0,
                });
            }
        }
        let rules = self.rules.lock().unwrap().clone();
        let header = cache::Header {
            app_version: self.app_version.clone(),
            rules: rules.fingerprint(),
            volumes,
            saved_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let snap = index.load().to_snapshot();
        let scope = self.scope.lock().unwrap().clone();
        self.dirty.store(false, Ordering::Relaxed);
        match cache::save(path, &header, &snap, &scope) {
            Ok(_) => self.note("Saved the index"),
            Err(e) => {
                self.note(format!("Could not save the index: {e}"));
                self.dirty.store(true, Ordering::Relaxed); // try again later
            }
        }
    }

    /// Saves after the first scan, then at most every five minutes while things change.
    fn saver(self: Arc<Self>) {
        let mut last = Instant::now();
        loop {
            for _ in 0..25 {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(200));
            }
            let forced = self.force_save.swap(false, Ordering::Relaxed);
            if forced
                || (self.dirty.load(Ordering::Relaxed) && last.elapsed() > Duration::from_secs(300))
            {
                self.save_cache();
                last = Instant::now();
            }
        }
    }

    // ------------------------------------------------------------------ main loop

    fn run(self: Arc<Self>) {
        if self.waiting.load(Ordering::Relaxed) {
            self.set(Status::Setup);
            while self.waiting.load(Ordering::Relaxed) {
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        let mut first = true;
        loop {
            if !buster_ntfs::can_read_volumes() {
                self.set(Status::NeedsElevation);
                // wait for the background service to appear (installed from that screen) or for the program to exit
                while !self.stop.load(Ordering::Relaxed) && !buster_ntfs::can_read_volumes() {
                    std::thread::sleep(Duration::from_secs(1));
                }
                if self.stop.load(Ordering::Relaxed) {
                    return;
                }
                self.set(Status::Starting);
            }
            let t0 = Instant::now();
            let rules = self.rules.lock().unwrap().clone();
            let scope_rules = (!rules.is_default()).then_some(rules.clone());
            let letters = self.mft_candidates();

            // 1. The saved index, if valid, is on screen straight away; whatever changed is caught up afterwards.
            let mut resume: HashMap<u8, JournalState> = HashMap::new();
            let mut from_cache = false;
            if first {
                if let Some(hit) = self.try_load_cache(&rules, &letters) {
                    resume = hit.resume;
                    *self.scope.lock().unwrap() = hit.scope;
                    let index = Arc::new(Index::new(hit.snapshot));
                    let _ = self.index.set(index);
                    *self.mft.lock().unwrap() = resume.keys().copied().collect();
                    self.publish_ready(t0, &letters, true);
                    from_cache = true;
                }
            }

            // 2. Scan the NTFS volumes that cannot be resumed (all of them without a usable saved index).
            let to_scan: Vec<u8> = letters
                .iter()
                .copied()
                .filter(|l| !resume.contains_key(l))
                .collect();
            let removed: Vec<u8> = self
                .mft
                .lock()
                .unwrap()
                .iter()
                .copied()
                .filter(|l| !letters.contains(l))
                .collect();
            let mut journals = resume.clone();
            if !to_scan.is_empty() || !removed.is_empty() || self.index.get().is_none() {
                for &l in &to_scan {
                    self.set_runtime(l, "scanning", 0, "");
                }
                let (b, js) =
                    match self.scan_all(&to_scan, !from_cache && self.index.get().is_none()) {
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
                let index = self
                    .index
                    .get_or_init(|| Arc::new(Index::new(Builder::default().finish())))
                    .clone();
                let mut replace = to_scan.clone();
                replace.extend(&removed);
                let delta = index.rebase_builder(b, &replace, scope_rules.as_ref());
                {
                    let mut sc = self.scope.lock().unwrap();
                    for &l in &removed {
                        sc.forget(l);
                    }
                    sc.absorb(delta);
                }
                journals.extend(to_scan.iter().copied().zip(js));
                *self.mft.lock().unwrap() = letters.clone();
                self.publish_ready(t0, &letters, false);
            }
            *self.mft.lock().unwrap() = letters.clone();
            *self.cursors.lock().unwrap() = journals.clone();
            let index = self.index.get().unwrap().clone();
            if !from_cache || !to_scan.is_empty() {
                self.force_save.store(true, Ordering::Relaxed); // the saved copy no longer matches
            }
            if first {
                first = false;
                for task in [
                    Engine::monitor as fn(Arc<Engine>),
                    Engine::saver as fn(Arc<Engine>),
                ] {
                    let me = self.clone();
                    std::thread::Builder::new()
                        .name("buster-background".into())
                        .spawn(move || task(me))
                        .expect("spawn background task");
                }
            }

            // 3. One watcher thread per volume; any invalidation ends them all and triggers a re-baseline.
            let run_stop = Arc::new(AtomicBool::new(false));
            let invalid: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
            let handles: Vec<_> = letters
                .iter()
                .map(|&letter| {
                    let start = journals.get(&letter).copied();
                    let (index, run_stop, invalid, me) = (
                        index.clone(),
                        run_stop.clone(),
                        invalid.clone(),
                        self.clone(),
                    );
                    std::thread::spawn(move || {
                        let end = match (Source::open(letter), start) {
                            (Ok(v), Some(js)) => v.watch(js, &run_stop, |changes, state| {
                                me.hold(&run_stop);
                                let changes = me.filter(changes);
                                if !changes.is_empty() {
                                    index.apply(changes);
                                    me.changed();
                                }
                                // the cursor moves only after the changes are in the index
                                me.cursors.lock().unwrap().insert(letter, state);
                            }),
                            (Err(e), _) => WatchEnd::Invalidated(e.to_string()),
                            (_, None) => WatchEnd::Invalidated("no journal position".into()),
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
                    "drives or folders changed, or manual re-index".into()
                } else {
                    "watcher stopped".into()
                }
            });
            self.note(format!("Indexing again: {reason}"));
            self.set(Status::Rebaselining { reason });
        }
    }

    /// Per-volume counts for the drive list, and the Ready status.
    fn publish_ready(&self, t0: Instant, letters: &[u8], from_cache: bool) {
        let Some(index) = self.index.get() else {
            return;
        };
        let g = index.load();
        let counts = g.volume_counts();
        for (&l, &n) in &counts {
            let state = self
                .runtime
                .lock()
                .unwrap()
                .get(&l)
                .map(|r| r.state.clone());
            if state.as_deref() != Some("scanning") || letters.contains(&l) {
                self.set_runtime(l, "ready", n, "");
            }
        }
        self.note(format!(
            "{} {} files in {:.1} s",
            if from_cache {
                "Loaded the saved index:"
            } else {
                "Scan finished:"
            },
            g.len(),
            t0.elapsed().as_secs_f64()
        ));
        self.set(Status::Ready {
            records: g.len() as u64,
            index_mb: g.heap_bytes() as f64 / 1e6,
            scan_secs: t0.elapsed().as_secs_f64(),
            volumes: letters.iter().map(|&c| format!("{}:", c as char)).collect(),
            from_cache,
        });
        self.changed();
    }

    /// Scan the MFT of every letter into one Builder (not yet finished, so walked drives can be merged in).
    fn scan_all(
        &self,
        letters: &[u8],
        report: bool,
    ) -> Result<(Builder, Vec<JournalState>), NtfsError> {
        let mut b = Builder::with_capacity(1_000_000, 24);
        let mut journals = Vec::new();
        for (n, &letter) in letters.iter().enumerate() {
            let mut vol = Source::open(letter)?;
            self.serials.lock().unwrap().insert(letter, vol.serial());
            let last = Mutex::new(Instant::now() - Duration::from_secs(1));
            let name = format!("{}:", letter as char);
            let (vt, vn) = (letters.len() as u32, n as u32);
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
        }
        Ok((b, journals))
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
            let rules = self.rules.lock().unwrap().clone();
            let present = buster_walk::drives();
            *self.present.lock().unwrap() = present.clone();

            let mut want_mft: Vec<u8> = present
                .iter()
                .filter(|d| plan(d, &cfg, &rules) == Plan::Mft)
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
                .filter(|d| plan(d, &cfg, &rules) == Plan::Walk)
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
            // a drive restored from the saved index keeps its old records visible until the new walk replaces them
            if self
                .runtime
                .lock()
                .unwrap()
                .get(&letter)
                .map_or(true, |r| r.state != "ready")
            {
                self.set_runtime(letter, "scanning", 0, "");
            }
            self.note(format!("Scanning drive {}:", letter as char));
            let (progress, done) = (AtomicU64::new(0), AtomicBool::new(false));
            let scanned = std::thread::scope(|sc| {
                sc.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        let state = self
                            .runtime
                            .lock()
                            .unwrap()
                            .get(&letter)
                            .map(|r| r.state.clone());
                        if state.as_deref() == Some("scanning") {
                            self.set_runtime(
                                letter,
                                "scanning",
                                progress.load(Ordering::Relaxed),
                                "",
                            );
                        }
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
                    self.note(format!("Could not read drive {}: {e}", letter as char));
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
            let rules = self.scoped_rules();
            let delta = index.replace_volume(letter, records, rules.as_ref());
            self.scope.lock().unwrap().absorb(delta);
            self.set_runtime(letter, "ready", tree.file_count() as u64 + 1, "");
            self.note(format!(
                "Drive {}: scanned, {} files",
                letter as char,
                tree.file_count() + 1
            ));
            self.changed();
            let end = buster_walk::watch(&mut tree, &stop, |changes, count| {
                self.hold(&stop);
                let changes = self.filter(changes);
                if !changes.is_empty() {
                    index.apply(changes);
                }
                self.set_runtime(letter, "ready", count as u64 + 1, "");
                self.changed();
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
        self.note(format!("Drive {}: removed from the index", letter as char));
        index.replace_volume(letter, Vec::new(), None);
        self.scope.lock().unwrap().forget(letter);
        self.runtime.lock().unwrap().remove(&letter);
        self.walkers.lock().unwrap().remove(&letter);
        self.refresh_volumes();
        self.changed();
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
    /// Best match first: exact name, name start, word start, then anything else; personal folders before system ones.
    Relevance,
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
    /// Search inside files: the line where the text was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    /// Search inside files: the line number of that line, and how often the first text occurs in the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_count: Option<u32>,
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
    /// Hide files and folders marked hidden or system.
    pub hide_hidden: bool,
    /// Created-time bounds in Unix milliseconds.
    pub created_after_ms: Option<i64>,
    pub created_before_ms: Option<i64>,
    /// Raw file attribute bits: all must be set / at least one must be set (0 = no rule) / none may be set.
    pub attr_all: u32,
    pub attr_any: u32,
    pub attr_none: u32,
    /// Texts a file must contain ("search inside files"); the rest of the query narrows which files are read.
    pub content: Vec<String>,
    /// How a search inside files reads (set by the app from the settings, never taken from the page).
    #[serde(skip)]
    pub content_options: ContentOptions,
}

impl Filters {
    /// The query for `text` under these filters.
    pub fn query(&self, text: &str) -> Query {
        Query::parse(text)
            .with_kinds(self.kinds)
            .with_hide_hidden(self.hide_hidden)
            .with_exts(&self.exts)
            .with_size_range(self.min_size, self.max_size)
            .with_modified_range(
                self.after_ms.map(unix_ms_to_filetime),
                self.before_ms.map(unix_ms_to_filetime),
            )
            .with_created_range(
                self.created_after_ms.map(unix_ms_to_filetime),
                self.created_before_ms.map(unix_ms_to_filetime),
            )
            .with_attrs(self.attr_all, self.attr_any, self.attr_none)
    }
}

/// Folders, kinds and years of everything that matches `text` under `f`.
pub fn facets_of(gen: &Generation, text: &str, f: &Filters) -> Facets {
    let ids = gen.search_first(&f.query(text), usize::MAX);
    gen.facets(&ids, 8)
}

/// Exact number of files that match `text` under `f`, without keeping the matches.
pub fn count_matches(gen: &Generation, text: &str, f: &Filters) -> usize {
    gen.search_count(&f.query(text))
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
    /// Best match first: every match is ranked, ordered lazily like the size sort.
    Ranked,
    /// Search inside files: matches arrive while background threads read the candidates, in the order found.
    Content,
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
    /// TopK and Ranked: the first `sorted_upto` ids are in final order.
    sorted_upto: usize,
    /// Ranked: `rank` keys packed with their ids, partly sorted like `ids`.
    ranked: Vec<u64>,
    /// Content mode: the background search that feeds `ids`.
    job: Option<Arc<ContentJob>>,
    /// Content mode: the matching line of each id, in the same order.
    snippets: Vec<Hit>,
}

impl Drop for Session {
    /// A search that is replaced stops reading files.
    fn drop(&mut self) {
        if let Some(j) = &self.job {
            j.cancel();
        }
    }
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
        let q = f.query(query);
        let job = (!f.content.is_empty()).then(|| {
            // folders cannot contain text; a type the query names (ext:, kind:, the Type menu) replaces "text files"
            let files = Filters {
                attr_none: f.attr_none | 0x10,
                ..f.clone()
            };
            let mut ids = gen.search_first(&files.query(query), usize::MAX);
            // a folder named in the search (in:, a path) is a deliberate choice; otherwise leave caches and packages out
            if !f.content_options.noise && !query.contains(['\\', '/']) {
                ids = gen.without_noise_folders(ids);
            }
            let any_type = f.kinds != 0 || !f.exts.is_empty();
            ContentJob::start(
                gen.clone(),
                content::candidates(&gen, ids, any_type, &f.content_options),
                &f.content,
                f.content_options.max_bytes,
            )
        });
        let mode = match key {
            _ if job.is_some() => Mode::Content,
            SortKey::None | SortKey::Name | SortKey::Relevance if q.is_listing() => Mode::Listing,
            SortKey::None => Mode::Scan,
            SortKey::Relevance => Mode::Ranked,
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
            ranked: Vec::new(),
            job,
            snippets: Vec::new(),
        };
        match mode {
            Mode::Content => s.sync(),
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
            Mode::Ranked => match s.gen.rank_top(&s.q, first_page.clamp(1, 512)) {
                // the best matches are already known; ranking all of them waits until someone scrolls past
                Some(top) if first_page <= 512 => {
                    s.sorted_upto = top.len();
                    s.ids = top;
                }
                _ => s.rank_all(first_page),
            },
        }
        s
    }

    /// Ranked mode: find and rank every match (the cheap first page was not enough, or not possible).
    fn rank_all(&mut self, upto: usize) {
        self.ids = self.gen.search_first(&self.q, usize::MAX);
        self.ranked = self.gen.rank(&self.q, &self.ids);
        self.complete = true;
        self.sorted_upto = 0;
        self.ensure_sorted(upto);
    }

    /// Content mode: take over the matches the background search has found so far.
    fn sync(&mut self) {
        if let Some(j) = &self.job {
            let (new, finished) = j.matches_from(self.ids.len());
            for (id, line) in new {
                self.ids.push(id);
                self.snippets.push(line);
            }
            self.complete = finished;
        }
    }

    /// The running "search inside files", if this session is one.
    pub fn content_job(&self) -> Option<Arc<ContentJob>> {
        self.job.clone()
    }

    fn fill(&mut self, upto: usize) {
        self.sync();
        if self.mode == Mode::Content {
            return; // the background search fills `ids`; a name scan would replace them
        }
        if self.mode == Mode::Ranked || self.complete || self.ids.len() >= upto {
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
        if self.mode == Mode::Ranked && !self.complete && upto > len {
            return self.rank_all(upto);
        }
        if self.mode == Mode::Ranked && !self.ranked.is_empty() && self.sorted_upto < upto.min(len)
        {
            let k = upto.max(self.sorted_upto * 2).max(512).min(len);
            let rest = &mut self.ranked[self.sorted_upto..];
            let n = k - self.sorted_upto;
            if n < rest.len() {
                rest.select_nth_unstable(n - 1);
            }
            rest[..n].sort_unstable();
            self.sorted_upto = k;
            self.ids = self.ranked.iter().map(|v| *v as u32).collect();
        }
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
    pub fn known(&mut self) -> (usize, bool) {
        self.sync();
        (self.ids.len(), self.complete)
    }

    /// Why the search text could not be used as typed, if so (a broken `regex:` term).
    pub fn problem(&self) -> Option<String> {
        self.q.problem().map(str::to_owned)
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
            .enumerate()
            .skip(offset)
            .take(limit)
            .map(|(pos, &i)| Row {
                name: g.name(i).to_string(),
                path: g.path(i),
                size: g.size(i),
                modified: filetime_to_unix_ms(g.mtime(i)),
                is_dir: g.is_dir(i),
                kind: g.kind(i),
                snippet: self.snippets.get(pos).map(|h| h.text.clone()),
                snippet_line: self.snippets.get(pos).map(|h| h.line),
                match_count: self.snippets.get(pos).map(|h| h.count),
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

    /// The first `limit` matches as rows, and whether there are more (for exporting a whole result list).
    pub fn all_rows(&mut self, limit: usize) -> (Vec<Row>, bool) {
        let mut rows = self.rows(0, limit + 1);
        let more = rows.len() > limit;
        rows.truncate(limit);
        (rows, more)
    }

    /// Content search: the line where the first text was found in the row at `pos`.
    pub fn line_at(&mut self, pos: usize) -> Option<u32> {
        self.sync();
        self.snippets.get(pos).map(|h| h.line)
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

    /// An engine that waits for setup forever: no scanning, but every query method works.
    fn idle_engine() -> Arc<Engine> {
        Engine::start(
            EngineOptions {
                drives: DriveConfig::default(),
                rules: ScopeRules::default(),
                cache_path: None,
                app_version: "test".into(),
                wait_for_setup: true,
            },
            |_| {},
            || {},
            |_| {},
        )
    }

    #[test]
    fn activity_log_keeps_the_latest_and_pause_is_noted_once() {
        let e = idle_engine();
        for i in 0..LOG_CAP + 5 {
            e.note(format!("event {i}"));
        }
        let log = e.activity();
        assert_eq!(log.len(), LOG_CAP);
        assert_eq!(log[0].text, "event 5");
        assert_eq!(log.last().unwrap().text, format!("event {}", LOG_CAP + 4));
        assert!(log.last().unwrap().at_ms > 1_000_000_000_000);
        e.set_paused(true);
        e.set_paused(true);
        assert!(e.paused());
        let paused = e
            .activity()
            .iter()
            .filter(|l| l.text == "Live updates paused")
            .count();
        assert_eq!(paused, 1);
        e.set_paused(false);
        assert!(!e.paused());
        // hold returns at once when not paused, and gives up when told to stop while paused
        e.hold(&AtomicBool::new(false));
        e.set_paused(true);
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            s2.store(true, Ordering::Relaxed);
        });
        let t0 = Instant::now();
        e.hold(&stop);
        assert!(t0.elapsed() >= Duration::from_millis(250));
        t.join().unwrap();
        e.stop();
    }

    #[test]
    fn explain_names_the_reason() {
        let e = idle_engine();
        assert_eq!(e.explain("notes.txt").state, "invalid");
        assert_eq!(e.explain("Q:\\a.txt").state, "missing");
        let drive = |kind, fs: &str| DriveInfo {
            letter: b'C',
            kind,
            fs: fs.into(),
            label: String::new(),
            serial: 1,
        };
        *e.present.lock().unwrap() = vec![drive(DriveKind::Fixed, "NTFS")];
        let mut b = Builder::default();
        let rec = |b: &mut Builder, id: u64, parent: u64, name: &str, attrs: u32| {
            b.push(&FileRecord {
                volume: b'C',
                file_id: id,
                parent_id: parent,
                name,
                size: 1,
                mtime: 0,
                ctime: 0,
                attrs,
            })
        };
        rec(&mut b, 5, 5, ".", 0x10);
        rec(&mut b, 6, 5, "Windows", 0x10);
        rec(&mut b, 7, 6, "kept.txt", 0);
        e.index.set(Arc::new(Index::new(b.finish()))).ok();
        // not on this PC's disk, so "missing" first; the rule check comes before the disk check for a skipped folder
        e.set_rules(ScopeRules {
            skip_root_names: vec!["Windows".into()],
            ..Default::default()
        });
        let x = e.explain("C:\\Windows\\kept.txt");
        assert_eq!(x.state, "skipped", "{x:?}");
        assert!(x.message.contains("Windows"));
        e.set_rules(ScopeRules::default());
        let x = e.explain("c:/Windows/kept.txt");
        assert_ne!(x.state, "skipped");
        *e.config.lock().unwrap() = DriveConfig {
            excluded: vec![b'C'],
            ..Default::default()
        };
        assert!(e.explain("C:\\a.txt").message.contains("not indexed"));
        e.stop();
    }

    #[test]
    fn best_match_ranks_exact_then_prefix_then_word_start_and_demotes_system_folders() {
        let mut b = Builder::default();
        let rec = |b: &mut Builder, id: u64, parent: u64, name: &str, attrs: u32| {
            b.push(&FileRecord {
                volume: b'C',
                file_id: id,
                parent_id: parent,
                name,
                size: 1,
                // report.pdf is the newest of the exact matches, the others are old (days since 2000 are what counts)
                mtime: if id == 105 {
                    (145_731 + 500) * 864_000_000_000
                } else {
                    1_000_000
                },
                ctime: 0,
                attrs,
            })
        };
        rec(&mut b, 5, 5, ".", 0x10);
        rec(&mut b, 10, 5, "Users", 0x10);
        rec(&mut b, 20, 5, "Windows", 0x10);
        rec(&mut b, 21, 20, "System32", 0x10);
        for (id, name) in [
            (100, "xreport.pdf"),
            (101, "my_report_final.pdf"),
            (102, "reporting.txt"),
            (103, "annual report.docx"),
            (104, "Report.xlsx"),
            (105, "report.pdf"),
        ] {
            rec(&mut b, id, 10, name, 0);
        }
        rec(&mut b, 106, 21, "report.dll", 0);
        let g = Index::new(b.finish()).load();
        let order = |q: &str| -> Vec<String> {
            let mut s = Session::new(
                g.clone(),
                q,
                &Filters::default(),
                SortKey::Relevance,
                false,
                3,
            );
            // pages must continue the same order
            let mut names: Vec<String> = s.rows(0, 3).into_iter().map(|r| r.name).collect();
            names.extend(s.rows(3, 10).into_iter().map(|r| r.name));
            assert_eq!(s.known(), (7, true));
            names
        };
        assert_eq!(
            order("report"),
            vec![
                "report.pdf",
                "Report.xlsx",
                "report.dll", // exact, but inside Windows: after the exact matches elsewhere
                "reporting.txt",
                "annual report.docx",
                "my_report_final.pdf",
                "xreport.pdf",
            ]
        );
        // with no text the order is simply by name
        let mut s = Session::new(
            g.clone(),
            "",
            &Filters::default(),
            SortKey::Relevance,
            false,
            5,
        );
        assert_eq!(s.rows(0, 1)[0].name, ".");
    }

    #[test]
    fn counts_agree_with_sessions() {
        let g = index(500);
        let f = Filters {
            min_size: Some(500),
            ..Default::default()
        };
        for text in ["", "file1", "file12 dat", "nothing"] {
            let mut s = Session::new(g.clone(), text, &f, SortKey::Size, true, 5);
            let all = s.known().0;
            assert!(s.known().1);
            assert_eq!(count_matches(&g, text, &f), all, "query {text:?}");
        }
        assert!(count_matches(&g, "file1", &Filters::default()) > count_matches(&g, "file1", &f));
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
