//! Live updates for a walked drive from `ReadDirectoryChangesW`.
//! The notifications only say *which path* changed; each affected directory is then re-listed and diffed against the
//! tree (`Tree::resync_dir`), which copes with renames, bursts and coalesced events without trusting the event order.

use super::*;
use std::collections::HashSet;
use std::os::windows::ffi::OsStrExt;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED,
    FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_CREATION,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE,
    FILE_NOTIFY_CHANGE_SIZE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

#[derive(Debug)]
pub enum WatchEnd {
    Stopped,
    /// The notification buffer overflowed: changes were lost, rescan the drive.
    Overflow,
    /// The drive went away (unplugged, share disconnected) or the watch failed.
    Gone(String),
}

const FILTER: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
    | FILE_NOTIFY_CHANGE_DIR_NAME
    | FILE_NOTIFY_CHANGE_ATTRIBUTES
    | FILE_NOTIFY_CHANGE_SIZE
    | FILE_NOTIFY_CHANGE_LAST_WRITE
    | FILE_NOTIFY_CHANGE_CREATION;

fn parse(buf: &[u8], tree: &Tree, dirty: &mut HashSet<u64>) {
    let u32_at = |o: usize| {
        buf.get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    let mut off = 0usize;
    loop {
        let (Some(next), Some(len)) = (u32_at(off), u32_at(off + 8)) else {
            break;
        };
        let Some(name) = buf.get(off + 12..off + 12 + len as usize) else {
            break;
        };
        let units: Vec<u16> = name
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        dirty.insert(tree.dir_for(&String::from_utf16_lossy(&units)));
        if next == 0 {
            break;
        }
        off += next as usize;
    }
}

fn flush(
    tree: &mut Tree,
    dirty: &mut HashSet<u64>,
    on_changes: &mut impl FnMut(Vec<Change>, usize),
) {
    let mut ids: Vec<u64> = dirty.drain().collect();
    ids.sort_unstable();
    let mut changes = Vec::new();
    for id in ids {
        if tree.contains_dir(id) {
            changes.extend(tree.resync_dir(id));
        }
    }
    if !changes.is_empty() {
        on_changes(changes, tree.file_count());
    }
}

/// Blocks until `stop` is set, the drive disappears or notifications overflow. Changes are delivered in debounced
/// batches (quiet for 300 ms, or at most every 2 s under a constant stream).
pub fn watch(
    tree: &mut Tree,
    stop: &AtomicBool,
    mut on_changes: impl FnMut(Vec<Change>, usize),
) -> WatchEnd {
    let wide: Vec<u16> = tree.root.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let h = CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY,
            7, // share read | write | delete
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            std::ptr::null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            return WatchEnd::Gone(format!("cannot watch the drive (error {})", GetLastError()));
        }
        let ev = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        let mut buf = vec![0u32; 16 * 1024]; // 64 KB, DWORD aligned as the API requires
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = ev;
        let (mut armed, mut first_dirty) = (false, Instant::now());
        let mut dirty: HashSet<u64> = HashSet::new();

        let end = loop {
            if stop.load(Ordering::Relaxed) {
                break WatchEnd::Stopped;
            }
            if !armed {
                let ok = ReadDirectoryChangesW(
                    h,
                    buf.as_mut_ptr() as *mut _,
                    (buf.len() * 4) as u32,
                    1,
                    FILTER,
                    std::ptr::null_mut(),
                    &mut ov,
                    None,
                );
                if ok == 0 {
                    break WatchEnd::Gone(format!("watching failed (error {})", GetLastError()));
                }
                armed = true;
            }
            match WaitForSingleObject(ev, if dirty.is_empty() { 1000 } else { 300 }) {
                WAIT_OBJECT_0 => {
                    armed = false;
                    let mut bytes = 0u32;
                    if GetOverlappedResult(h, &ov, &mut bytes, 0) == 0 {
                        break WatchEnd::Gone(format!("watching ended (error {})", GetLastError()));
                    }
                    if bytes == 0 {
                        break WatchEnd::Overflow;
                    }
                    if dirty.is_empty() {
                        first_dirty = Instant::now();
                    }
                    parse(
                        std::slice::from_raw_parts(buf.as_ptr() as *const u8, bytes as usize),
                        tree,
                        &mut dirty,
                    );
                    if first_dirty.elapsed() > Duration::from_secs(2) {
                        flush(tree, &mut dirty, &mut on_changes);
                    }
                }
                WAIT_TIMEOUT => {
                    if !dirty.is_empty() {
                        flush(tree, &mut dirty, &mut on_changes);
                    } else if std::fs::metadata(&tree.root).is_err() {
                        break WatchEnd::Gone("the drive is no longer available".into());
                    }
                }
                _ => break WatchEnd::Gone("waiting for changes failed".into()),
            }
        };
        if armed {
            // the kernel may still write into `buf`: cancel and wait before freeing it
            CancelIoEx(h, &ov);
            let mut b = 0u32;
            GetOverlappedResult(h, &ov, &mut b, 1);
        }
        CloseHandle(ev);
        CloseHandle(h);
        end
    }
}
