//! The background service: reads the NTFS master file table and the USN journal with administrator rights and hands the
//! results to the Buster window over a named pipe, so the window itself can run as a normal user.
//!
//! The service answers four requests only (see `wire`): ping, volume info, a full scan and a journal watch. It sends file
//! names and metadata, never file contents. Any interactive user of the PC can connect (the pipe's access list says so),
//! so on a PC shared by several people everyone can see everyone's file names through it, like in other MFT-based search
//! tools; that is why installing the service is a separate, explicit step.

use crate::wire::{self, Frame, RecordWriter, Request, BATCH, VERSION};
use crate::{JournalState, Volume, WatchEnd};
use buster_core::{FileRecord, RecordSink};
use std::fs::File;
use std::io;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    GetLastError, LocalFree, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE, NO_ERROR,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SetServiceStatus, StartServiceCtrlDispatcherW,
    SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
    SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STOPPED, SERVICE_STOP_PENDING,
    SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
};

pub const PIPE_NAME: &str = r"\\.\pipe\BusterIndexer";
/// The name the service is installed under.
pub const SERVICE_NAME: &str = "BusterIndexer";
/// Full access for the system and administrators; read and write for the people logged on at the PC.
const SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn create_pipe(first: bool) -> io::Result<File> {
    let sddl = wide(SDDL);
    let mut sd = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    let name = wide(PIPE_NAME);
    // the first instance is created exclusively, so no other program can have taken the name before the service
    let open = PIPE_ACCESS_DUPLEX
        | if first {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
    let h = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            1 << 20,
            1 << 16,
            0,
            &sa,
        )
    };
    let err = io::Error::last_os_error();
    unsafe { LocalFree(sd as _) };
    if h == INVALID_HANDLE_VALUE {
        return Err(err);
    }
    Ok(unsafe { File::from_raw_handle(h as RawHandle) })
}

/// Connections handled at the same time; further ones are closed at once, so a program that connects and says nothing
/// cannot use up the service's threads.
const MAX_CLIENTS: usize = 32;
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// Answer clients until `stop` is set (and something connects to wake the accept loop: see `wake`).
pub fn serve(stop: Arc<AtomicBool>) -> io::Result<()> {
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        let pipe = create_pipe(first)?;
        first = false;
        let h = std::os::windows::io::AsRawHandle::as_raw_handle(&pipe);
        let ok = unsafe { ConnectNamedPipe(h as _, std::ptr::null_mut()) } != 0
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if !ok || stop.load(Ordering::Relaxed) {
            continue;
        }
        if ACTIVE.fetch_add(1, Ordering::Relaxed) >= MAX_CLIENTS {
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
            continue; // dropping the pipe closes it
        }
        let stop = stop.clone();
        std::thread::spawn(move || {
            handle(pipe, &stop);
            ACTIVE.fetch_sub(1, Ordering::Relaxed);
        });
    }
    Ok(())
}

/// Connect once, to make a `serve` loop that is waiting for a client notice that it should stop.
pub fn wake() {
    let _ = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME);
}

fn handle(mut pipe: File, stop: &Arc<AtomicBool>) {
    let req = match wire::read_request(&mut pipe) {
        Ok(r) => r,
        Err(e) => {
            let _ = wire::write_frame(&mut pipe, &Frame::Error(e.to_string()));
            return;
        }
    };
    let out = Arc::new(Mutex::new(pipe));
    let say = |f: Frame| wire::write_frame(&mut *out.lock().unwrap(), &f);
    let result: Result<(), String> = (|| match req {
        Request::Ping => say(Frame::Pong(VERSION)).map_err(|e| e.to_string()),
        Request::Info { letter, saved } => {
            let v = Volume::open(letter).map_err(|e| e.to_string())?;
            say(Frame::Info {
                serial: v.serial(),
                estimated: v.estimated_records(),
                resumable: saved.is_some_and(|s| v.can_resume(&s)),
            })
            .map_err(|e| e.to_string())
        }
        Request::Scan { letter } => scan(letter, &out),
        Request::Watch { letter, start } => watch(letter, start, &out, stop),
    })();
    if let Err(m) = result {
        let _ = wire::write_frame(&mut *out.lock().unwrap(), &Frame::Error(m));
    }
}

/// Sends the records of a scan to the client in batches.
struct WireSink {
    out: Arc<Mutex<File>>,
    buf: RecordWriter,
}

impl WireSink {
    fn flush(&mut self) {
        if self.buf.count > 0 {
            let frame = Frame::Records(self.buf.take());
            // a client that went away is noticed by the next write of the scan's end; the scan itself is short
            let _ = wire::write_frame(&mut *self.out.lock().unwrap(), &frame);
        }
    }
}

impl RecordSink for WireSink {
    fn push(&mut self, r: &FileRecord) -> bool {
        self.buf.push(r);
        if self.buf.count as usize >= BATCH {
            self.flush();
        }
        true
    }
}

fn scan(letter: u8, out: &Arc<Mutex<File>>) -> Result<(), String> {
    let mut vol = Volume::open(letter).map_err(|e| e.to_string())?;
    let mut sink = WireSink {
        out: out.clone(),
        buf: RecordWriter::default(),
    };
    let last = AtomicU64::new(0);
    let t0 = Instant::now();
    let journal = vol
        .scan(&mut sink, &|done, total| {
            let now = t0.elapsed().as_millis() as u64;
            if now.saturating_sub(last.load(Ordering::Relaxed)) >= 100 {
                last.store(now, Ordering::Relaxed);
                let _ =
                    wire::write_frame(&mut *out.lock().unwrap(), &Frame::Progress { done, total });
            }
        })
        .map_err(|e| e.to_string())?;
    sink.flush();
    wire::write_frame(&mut *out.lock().unwrap(), &Frame::ScanEnd(journal))
        .map_err(|e| e.to_string())
}

fn watch(
    letter: u8,
    start: JournalState,
    out: &Arc<Mutex<File>>,
    global_stop: &Arc<AtomicBool>,
) -> Result<(), String> {
    let vol = Volume::open(letter).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    // a beat every second lets the client's reader notice a stop, and tells us when the client has gone
    let beat = {
        let (out, stop, global) = (out.clone(), stop.clone(), global_stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(1));
                if global.load(Ordering::Relaxed)
                    || wire::write_frame(&mut *out.lock().unwrap(), &Frame::Heartbeat).is_err()
                {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        })
    };
    let end = vol.watch(start, &stop, |changes, state| {
        if wire::write_frame(&mut *out.lock().unwrap(), &Frame::Batch(changes, state)).is_err() {
            stop.store(true, Ordering::Relaxed);
        }
    });
    stop.store(true, Ordering::Relaxed);
    let _ = beat.join();
    let why = match end {
        WatchEnd::Stopped => None,
        WatchEnd::Invalidated(m) => Some(m),
    };
    wire::write_frame(&mut *out.lock().unwrap(), &Frame::WatchEnd(why)).map_err(|e| e.to_string())
}

// ---- the Windows service wrapper ----

static STATUS_HANDLE: AtomicIsize = AtomicIsize::new(0);
static STOP: AtomicBool = AtomicBool::new(false);

fn set_state(state: u32, wait_ms: u32) {
    let accepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
    } else {
        0
    };
    let st = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: accepted,
        dwWin32ExitCode: NO_ERROR,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: wait_ms,
    };
    unsafe { SetServiceStatus(STATUS_HANDLE.load(Ordering::Relaxed) as _, &st) };
}

unsafe extern "system" fn control(
    code: u32,
    _ev: u32,
    _data: *mut std::ffi::c_void,
    _ctx: *mut std::ffi::c_void,
) -> u32 {
    if code == SERVICE_CONTROL_STOP || code == SERVICE_CONTROL_SHUTDOWN {
        set_state(SERVICE_STOP_PENDING, 5000);
        STOP.store(true, Ordering::Relaxed);
    }
    NO_ERROR
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let name = wide(SERVICE_NAME);
    let h = RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), std::ptr::null());
    if h.is_null() {
        return;
    }
    STATUS_HANDLE.store(h as isize, Ordering::Relaxed);
    set_state(SERVICE_START_PENDING, 3000);
    let stop = Arc::new(AtomicBool::new(false));
    let server = {
        let stop = stop.clone();
        std::thread::spawn(move || serve(stop))
    };
    set_state(SERVICE_RUNNING, 0);
    while !STOP.load(Ordering::Relaxed) && !server.is_finished() {
        std::thread::sleep(Duration::from_millis(200));
    }
    stop.store(true, Ordering::Relaxed);
    wake();
    let _ = server.join();
    set_state(SERVICE_STOPPED, 0);
}

/// Run as the Windows service (the program was started by the service manager with `--service`). Returns when the
/// service has stopped. Returns false at once when the program was not started by the service manager.
pub fn run_as_service() -> bool {
    let mut name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: std::ptr::null_mut(),
            lpServiceProc: None,
        },
    ];
    unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) != 0 }
}
