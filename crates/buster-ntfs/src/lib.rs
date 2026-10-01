//! Windows NTFS backend: raw-volume MFT scan + USN journal watcher. See ADR 0.1.
//! Needs Administrator (raw volume handle). `Volume::open` reports `NtfsError::NeedsElevation` instead of failing silently.

pub mod parse;
pub mod remote;
pub mod service;
pub mod wire;

pub use remote::{can_read_volumes, service_available, Remote, Source};

use buster_core::{Change, FileRecord, OwnedRecord, RecordSink};
use parse::{apply_fixups, mft_runs, parse_record, Name, Parsed};
use rayon::prelude::*;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows_sys::Win32::System::IO::DeviceIoControl;

const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
const FSCTL_GET_NTFS_FILE_RECORD: u32 = 0x0009_0068;
const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00F4;
const FSCTL_READ_USN_JOURNAL: u32 = 0x0009_00BB;
const FSCTL_CREATE_USN_JOURNAL: u32 = 0x0009_00E7;
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_JOURNAL_DELETE_IN_PROGRESS: i32 = 1178;
const ERROR_JOURNAL_NOT_ACTIVE: i32 = 1179;
const ERROR_JOURNAL_ENTRY_DELETED: i32 = 1181;
const PIECE: usize = 8 << 20;
const READERS: usize = 4;
const REF_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
/// data/overwrite/extend/truncate, create, delete, rename old/new, basic info, hard link, close
const REASON_MASK: u32 =
    0x1 | 0x2 | 0x4 | 0x100 | 0x200 | 0x1000 | 0x2000 | 0x8000 | 0x10000 | 0x8000_0000;

#[derive(Debug)]
pub enum NtfsError {
    /// Raw volume access denied: process is not elevated.
    NeedsElevation,
    NotNtfs(String),
    Io(io::Error),
    Parse(&'static str),
}

impl std::fmt::Display for NtfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NtfsError::NeedsElevation => write!(
                f,
                "Administrator rights are required to read the NTFS master file table"
            ),
            NtfsError::NotNtfs(v) => write!(f, "volume {v} is not NTFS or cannot be opened"),
            NtfsError::Io(e) => write!(f, "I/O error: {e}"),
            NtfsError::Parse(m) => write!(f, "MFT parse error: {m}"),
        }
    }
}

impl std::error::Error for NtfsError {}

impl From<io::Error> for NtfsError {
    fn from(e: io::Error) -> Self {
        NtfsError::Io(e)
    }
}

/// True when the process token is elevated.
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            tok,
            TokenElevation,
            &mut e as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret,
        );
        CloseHandle(tok);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// Drive letters of fixed NTFS volumes.
pub fn ntfs_volumes() -> Vec<u8> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u8 {
        if mask >> i & 1 == 0 {
            continue;
        }
        let root: Vec<u16> = format!("{}:\\", (b'A' + i) as char)
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            if GetDriveTypeW(root.as_ptr()) != 3 {
                continue; // DRIVE_FIXED
            }
            let mut fs = [0u16; 32];
            if GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                32,
            ) != 0
            {
                let n = fs.iter().position(|&c| c == 0).unwrap_or(32);
                if String::from_utf16_lossy(&fs[..n]) == "NTFS" {
                    out.push(b'A' + i);
                }
            }
        }
    }
    out
}

fn ioctl(f: &File, code: u32, input: &[u8], out: &mut [u8]) -> io::Result<usize> {
    let mut ret = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            f.as_raw_handle() as _,
            code,
            if input.is_empty() {
                std::ptr::null()
            } else {
                input.as_ptr() as *const _
            },
            input.len() as u32,
            out.as_mut_ptr() as *mut _,
            out.len() as u32,
            &mut ret,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(ret as usize)
    }
}

fn rd_u32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd_u64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Journal identity + resume cursor. Persist with the index snapshot (ADR 0.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalState {
    pub journal_id: u64,
    pub next_usn: i64,
}

#[derive(Debug)]
pub enum WatchEnd {
    Stopped,
    /// Journal deleted, wrapped past our cursor, or replaced: caller must re-baseline (full rescan).
    Invalidated(String),
}

pub struct Volume {
    pub letter: u8,
    file: File,
    bytes_per_cluster: u64,
    frs: usize,
    mft_start_lcn: u64,
    mft_valid_len: u64,
    serial: u64,
}

impl Volume {
    pub fn open(letter: u8) -> Result<Volume, NtfsError> {
        let path = format!("\\\\.\\{}:", letter as char);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(7)
            .open(&path)
            .map_err(|e| {
                if e.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
                    NtfsError::NeedsElevation
                } else {
                    NtfsError::NotNtfs(path.clone())
                }
            })?;
        let mut d = [0u8; 128];
        ioctl(&file, FSCTL_GET_NTFS_VOLUME_DATA, &[], &mut d)
            .map_err(|_| NtfsError::NotNtfs(path))?;
        Ok(Volume {
            letter,
            file,
            bytes_per_cluster: rd_u32(&d, 44) as u64,
            frs: rd_u32(&d, 48) as usize,
            mft_valid_len: rd_u64(&d, 56),
            mft_start_lcn: rd_u64(&d, 64),
            serial: rd_u64(&d, 0),
        })
    }

    /// Query the USN journal, creating it (32 MB, like other indexers do) when the volume has none.
    pub fn journal(&self) -> io::Result<JournalState> {
        let mut d = [0u8; 80];
        match ioctl(&self.file, FSCTL_QUERY_USN_JOURNAL, &[], &mut d) {
            Ok(_) => {}
            Err(e) if e.raw_os_error() == Some(ERROR_JOURNAL_NOT_ACTIVE) => {
                let mut inp = [0u8; 16];
                inp[0..8].copy_from_slice(&(32u64 << 20).to_le_bytes());
                inp[8..16].copy_from_slice(&(4u64 << 20).to_le_bytes());
                ioctl(&self.file, FSCTL_CREATE_USN_JOURNAL, &inp, &mut [])?;
                ioctl(&self.file, FSCTL_QUERY_USN_JOURNAL, &[], &mut d)?;
            }
            Err(e) => return Err(e),
        }
        Ok(JournalState {
            journal_id: rd_u64(&d, 0),
            next_usn: rd_u64(&d, 16) as i64,
        })
    }

    /// NTFS volume serial number: tells a different disk apart from the one a saved index was built from.
    pub fn serial(&self) -> u64 {
        self.serial
    }

    /// Can a saved cursor still be replayed? True when the journal is the same one (same id) and has not
    /// discarded records between the cursor and now. False means the journal was deleted, recreated or wrapped,
    /// and the volume must be scanned again.
    pub fn can_resume(&self, saved: &JournalState) -> bool {
        let mut d = [0u8; 80];
        if ioctl(&self.file, FSCTL_QUERY_USN_JOURNAL, &[], &mut d).is_err() {
            return false;
        }
        let (id, next, lowest) = (rd_u64(&d, 0), rd_u64(&d, 16) as i64, rd_u64(&d, 24) as i64);
        id == saved.journal_id && saved.next_usn >= lowest && saved.next_usn <= next
    }

    /// Estimated record count, for progress display.
    pub fn estimated_records(&self) -> u64 {
        self.mft_valid_len / self.frs as u64
    }

    fn mft_extents(&mut self) -> Result<Vec<(u64, u64)>, NtfsError> {
        let mut rec = vec![0u8; self.frs];
        self.file
            .seek(SeekFrom::Start(self.mft_start_lcn * self.bytes_per_cluster))?;
        self.file.read_exact(&mut rec)?;
        if !apply_fixups(&mut rec, true) {
            return Err(NtfsError::Parse("$MFT record fixup mismatch"));
        }
        let (runs, _) = mft_runs(&rec).ok_or(NtfsError::Parse(
            "$MFT has no non-resident $DATA (attribute list not supported)",
        ))?;
        Ok(runs)
    }

    /// Full MFT scan. Pushes every in-use base record name into `b`; calls `progress(done, estimated_total)`.
    /// Returns the journal state captured *before* scanning, so events during the scan are replayed afterwards.
    /// Records with an $ATTRIBUTE_LIST are held back and merged with their extension records before pushing.
    pub fn scan(
        &mut self,
        b: &mut dyn RecordSink,
        progress: &(dyn Fn(u64, u64) + Sync),
    ) -> Result<JournalState, NtfsError> {
        use std::os::windows::fs::FileExt;
        use std::sync::atomic::AtomicUsize;
        let journal = self.journal().map_err(NtfsError::Io)?;
        let runs = self.mft_extents()?;
        let (frs, bpc, total, letter) = (
            self.frs,
            self.bytes_per_cluster,
            self.estimated_records(),
            self.letter,
        );
        // Split the MFT into pieces: (volume byte offset, length, first record number)
        let mut pieces: Vec<(u64, usize, u64)> = Vec::new();
        let (mut left, mut rec_no) = (self.mft_valid_len, 0u64);
        for (lcn, clusters) in runs {
            let (mut off, mut run_left) = (lcn * bpc, (clusters * bpc).min(left));
            left -= run_left;
            while run_left > 0 {
                let n = (run_left as usize).min(PIECE);
                pieces.push((off, n, rec_no));
                off += n as u64;
                run_left -= n as u64;
                rec_no += (n / frs) as u64;
            }
        }
        let file = std::sync::Arc::new(self.file.try_clone()?);
        let next = std::sync::Arc::new(AtomicUsize::new(0));
        let pieces = std::sync::Arc::new(pieces);
        let (tx, rx) = std::sync::mpsc::sync_channel::<io::Result<(u64, Vec<u8>)>>(READERS * 2);
        // Several outstanding reads keep NVMe queues busy; positional reads need no shared file pointer.
        for _ in 0..READERS {
            let (file, next, pieces, tx) = (file.clone(), next.clone(), pieces.clone(), tx.clone());
            std::thread::spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(off, len, first)) = pieces.get(i) else {
                    return;
                };
                let mut buf = vec![0u8; len];
                let mut got = 0;
                while got < len {
                    match file.seek_read(&mut buf[got..], off + got as u64) {
                        Ok(0) => break,
                        Ok(n) => got += n,
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            return;
                        }
                    }
                }
                if tx.send(Ok((first, buf))).is_err() {
                    return;
                }
            });
        }
        drop(tx);
        let (mut t_wait, mut t_par, mut t_push) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let mut tw = std::time::Instant::now();
        let mut done = 0u64;
        let mut ext: Vec<Parsed> = Vec::new();
        let mut held: std::collections::HashMap<u64, Parsed> = std::collections::HashMap::new();
        for piece in rx {
            t_wait += tw.elapsed();
            let (first, mut buf) = piece?;
            let tp = std::time::Instant::now();
            let parsed: Vec<Parsed> = buf
                .par_chunks_mut(frs)
                .enumerate()
                .filter_map(|(i, rec)| {
                    if !apply_fixups(rec, true) {
                        return None;
                    }
                    parse_record(rec, first + i as u64)
                })
                .collect();
            t_par += tp.elapsed();
            let tq = std::time::Instant::now();
            for p in parsed {
                if p.base != 0 {
                    ext.push(p);
                } else if p.has_attr_list {
                    held.insert(p.index, p);
                } else {
                    push_parsed(b, letter, &p);
                }
            }
            t_push += tq.elapsed();
            done += (buf.len() / frs) as u64;
            progress(done, total);
            tw = std::time::Instant::now();
        }
        for e in ext {
            if let Some(h) = held.get_mut(&e.base) {
                h.merge_extension(e);
            }
        }
        for (_, mut h) in held {
            parse::pick_names(&mut h.names);
            push_parsed(b, letter, &h);
        }
        if std::env::var_os("BUSTER_PROF").is_some() {
            eprintln!("scan prof: wait_for_read={t_wait:?} parallel_parse={t_par:?} serial_push={t_push:?}");
        }
        Ok(journal)
    }

    /// Re-read one MFT record by index. None = record not in use (deleted) or unreadable.
    fn read_record(&self, index: u64) -> Option<Parsed> {
        let mut out = vec![0u8; 12 + self.frs];
        let n = ioctl(
            &self.file,
            FSCTL_GET_NTFS_FILE_RECORD,
            &index.to_le_bytes(),
            &mut out,
        )
        .ok()?;
        // The API returns the nearest in-use record <= requested; a different number means `index` is free.
        if n < 12 || rd_u64(&out, 0) & REF_MASK != index {
            return None;
        }
        let len = (rd_u32(&out, 8) as usize).min(out.len() - 12);
        let rec = &mut out[12..12 + len];
        apply_fixups(rec, false);
        parse_record(rec, index)
    }

    /// Blocks reading the USN journal from `start`, calling `on_batch` with debounced changes.
    /// Each touched file id is re-read from the MFT, so hard links/renames/moves come from disk truth, not from USN reasons.
    pub fn watch(
        &self,
        start: JournalState,
        stop: &AtomicBool,
        mut on_batch: impl FnMut(Vec<Change>, JournalState),
    ) -> WatchEnd {
        let mut next = start.next_usn;
        let mut buf = vec![0u8; 1 << 16];
        let mut touched: BTreeSet<u64> = BTreeSet::new();
        let mut last_cursor = std::time::Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let mut inp = [0u8; 40];
            inp[0..8].copy_from_slice(&next.to_le_bytes());
            inp[8..12].copy_from_slice(&REASON_MASK.to_le_bytes());
            inp[16..24].copy_from_slice(&1u64.to_le_bytes()); // Timeout: seconds, lets us observe `stop`
            inp[24..32].copy_from_slice(&1u64.to_le_bytes()); // BytesToWaitFor
            inp[32..40].copy_from_slice(&start.journal_id.to_le_bytes());
            let n = match ioctl(&self.file, FSCTL_READ_USN_JOURNAL, &inp, &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    return match e.raw_os_error() {
                        Some(ERROR_JOURNAL_ENTRY_DELETED)
                        | Some(ERROR_JOURNAL_NOT_ACTIVE)
                        | Some(ERROR_JOURNAL_DELETE_IN_PROGRESS) => {
                            WatchEnd::Invalidated(format!("USN journal invalid: {e}"))
                        }
                        _ => WatchEnd::Invalidated(format!("USN read failed: {e}")),
                    };
                }
            };
            if n < 8 {
                continue;
            }
            next = rd_u64(&buf, 0) as i64;
            let mut off = 8;
            while off + 60 <= n {
                let len = rd_u32(&buf, off) as usize;
                if len < 60 || off + len > n {
                    break;
                }
                let major = u16::from_le_bytes([buf[off + 4], buf[off + 5]]);
                if major == 2 {
                    touched.insert(rd_u64(&buf, off + 8) & REF_MASK);
                }
                off += len;
            }
            if touched.is_empty() {
                // nothing changed: still report the cursor now and then so a saved index never lags behind the journal
                if last_cursor.elapsed() > Duration::from_secs(30) {
                    last_cursor = std::time::Instant::now();
                    on_batch(
                        Vec::new(),
                        JournalState {
                            journal_id: start.journal_id,
                            next_usn: next,
                        },
                    );
                }
                continue;
            }
            // Debounce: collect whatever else arrives in the next 30 ms into the same batch.
            std::thread::sleep(Duration::from_millis(30));
            let changes: Vec<Change> = touched
                .iter()
                .map(|&id| ((self.letter, id), self.records_for(id)))
                .collect();
            touched.clear();
            on_batch(
                changes,
                JournalState {
                    journal_id: start.journal_id,
                    next_usn: next,
                },
            );
        }
        WatchEnd::Stopped
    }

    fn records_for(&self, id: u64) -> Vec<OwnedRecord> {
        let Some(mut p) = self.read_record(id) else {
            return vec![];
        };
        if p.base != 0 {
            return vec![]; // extension record: its base gets its own USN event
        }
        for r in std::mem::take(&mut p.ext_refs) {
            if let Some(e) = self.read_record(r) {
                p.merge_extension(e);
            }
        }
        parse::pick_names(&mut p.names);
        p.names
            .iter()
            .filter(|n| visible(&p, n))
            .map(|n| owned(self.letter, &p, n))
            .collect()
    }
}

fn owned(letter: u8, p: &Parsed, n: &Name) -> OwnedRecord {
    OwnedRecord {
        volume: letter,
        file_id: p.index,
        parent_id: n.parent,
        name: n.name.clone(),
        size: if p.is_dir { 0 } else { p.size.unwrap_or(0) },
        mtime: p.mtime,
        ctime: p.ctime,
        attrs: p.attrs,
    }
}

/// NTFS metafiles ($MFT, $Extend and its direct children, ...) are not user files.
fn visible(p: &Parsed, n: &Name) -> bool {
    (p.index >= 24 || p.index == 5) && (n.parent >= 24 || n.parent == 5)
}

fn push_parsed(b: &mut dyn RecordSink, letter: u8, p: &Parsed) {
    for n in p.names.iter().filter(|n| visible(p, n)) {
        b.push(&FileRecord {
            volume: letter,
            file_id: p.index,
            parent_id: n.parent,
            name: &n.name,
            size: if p.is_dir { 0 } else { p.size.unwrap_or(0) },
            mtime: p.mtime,
            ctime: p.ctime,
            attrs: p.attrs,
        });
    }
}
