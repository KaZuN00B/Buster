//! Reading volumes through the background service, for a window that is not elevated.
//!
//! `Source` is what the engine uses: a `Volume` opened directly when the program is elevated, otherwise the same
//! operations answered by the service over its named pipe (see `service` and `wire`).

use crate::service::PIPE_NAME;
use crate::wire::{self, Frame, Request, VERSION};
use crate::{JournalState, NtfsError, Volume, WatchEnd};
use buster_core::{Change, RecordSink};
use std::fs::File;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

const ERROR_PIPE_BUSY: i32 = 231;

/// Open the pipe and send `req`. `Err` with `NotFound` means no service is listening.
fn request(req: &Request) -> io::Result<File> {
    let t = Instant::now();
    let mut f = loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(PIPE_NAME)
        {
            Ok(f) => break f,
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && t.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    };
    f.write_all(&wire::encode_request(req))?;
    Ok(f)
}

fn lost(e: io::Error) -> NtfsError {
    NtfsError::Io(io::Error::new(
        e.kind(),
        format!("the Buster background service stopped answering ({e})"),
    ))
}

/// Is the background service installed, running and speaking this version of the protocol?
pub fn service_available() -> bool {
    let Ok(mut f) = request(&Request::Ping) else {
        return false;
    };
    matches!(wire::read_frame(&mut f), Ok(Frame::Pong(v)) if v == VERSION)
}

/// Can this process open a volume itself? Asks the system instead of looking at the token: with UAC switched off every
/// token of an administrator account looks elevated, and a restricted token can still be refused.
fn volumes_readable() -> bool {
    match crate::ntfs_volumes().first() {
        Some(&l) => !matches!(Volume::open(l), Err(NtfsError::NeedsElevation)),
        None => crate::is_elevated(),
    }
}

/// Can this process read NTFS volumes, directly or through the service?
pub fn can_read_volumes() -> bool {
    volumes_readable() || service_available()
}

pub struct Remote {
    letter: u8,
    serial: u64,
    estimated: u64,
}

/// What the service said when it could not do something.
fn refused(m: String) -> NtfsError {
    if m.contains("not NTFS") {
        NtfsError::NotNtfs(m)
    } else {
        NtfsError::Io(io::Error::other(m))
    }
}

impl Remote {
    pub fn open(letter: u8) -> Result<Remote, NtfsError> {
        let mut f = match request(&Request::Info {
            letter,
            saved: None,
        }) {
            Ok(f) => f,
            // nothing listens: the same situation as having no rights
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(NtfsError::NeedsElevation),
            Err(e) => return Err(lost(e)),
        };
        match wire::read_frame(&mut f).map_err(lost)? {
            Frame::Info {
                serial, estimated, ..
            } => Ok(Remote {
                letter,
                serial,
                estimated,
            }),
            Frame::Error(m) => Err(refused(m)),
            _ => Err(NtfsError::Parse("unexpected answer from the service")),
        }
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn estimated_records(&self) -> u64 {
        self.estimated
    }

    pub fn can_resume(&self, saved: &JournalState) -> bool {
        let Ok(mut f) = request(&Request::Info {
            letter: self.letter,
            saved: Some(*saved),
        }) else {
            return false;
        };
        matches!(
            wire::read_frame(&mut f),
            Ok(Frame::Info {
                resumable: true,
                ..
            })
        )
    }

    pub fn scan(
        &mut self,
        sink: &mut dyn RecordSink,
        progress: &(dyn Fn(u64, u64) + Sync),
    ) -> Result<JournalState, NtfsError> {
        let mut f = request(&Request::Scan {
            letter: self.letter,
        })
        .map_err(lost)?;
        loop {
            match wire::read_frame(&mut f).map_err(lost)? {
                Frame::Records(raw) => wire::decode_records(&raw, |r| {
                    sink.push(r);
                })
                .map_err(lost)?,
                Frame::Progress { done, total } => progress(done, total),
                Frame::ScanEnd(j) => return Ok(j),
                Frame::Error(m) => return Err(refused(m)),
                _ => {}
            }
        }
    }

    /// Like `Volume::watch`: returns when `stop` is set, or the journal can no longer be followed.
    pub fn watch(
        &self,
        start: JournalState,
        stop: &AtomicBool,
        mut on_batch: impl FnMut(Vec<Change>, JournalState),
    ) -> WatchEnd {
        let mut f = match request(&Request::Watch {
            letter: self.letter,
            start,
        }) {
            Ok(f) => f,
            Err(e) => return WatchEnd::Invalidated(lost(e).to_string()),
        };
        // reading blocks, so it happens on its own thread; the service sends a beat every second, which lets that
        // thread find out soon that nobody listens any more
        let (tx, rx) = channel();
        std::thread::spawn(move || loop {
            let frame = wire::read_frame(&mut f);
            let done = frame.is_err();
            if tx.send(frame).is_err() || done {
                return;
            }
        });
        while !stop.load(Ordering::Relaxed) {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(Ok(Frame::Batch(changes, state))) => on_batch(changes, state),
                Ok(Ok(Frame::WatchEnd(None))) => return WatchEnd::Stopped,
                Ok(Ok(Frame::WatchEnd(Some(m)))) | Ok(Ok(Frame::Error(m))) => {
                    return WatchEnd::Invalidated(m)
                }
                Ok(Ok(_)) => {}
                Ok(Err(e)) => return WatchEnd::Invalidated(lost(e).to_string()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return WatchEnd::Invalidated("the connection to the service ended".into())
                }
            }
        }
        WatchEnd::Stopped
    }
}

/// A volume read directly (elevated) or through the service.
pub enum Source {
    Local(Volume),
    Remote(Remote),
}

impl Source {
    pub fn open(letter: u8) -> Result<Source, NtfsError> {
        match Volume::open(letter) {
            Ok(v) => Ok(Source::Local(v)),
            Err(NtfsError::NeedsElevation) => Remote::open(letter).map(Source::Remote),
            Err(e) => Err(e),
        }
    }

    pub fn serial(&self) -> u64 {
        match self {
            Source::Local(v) => v.serial(),
            Source::Remote(r) => r.serial(),
        }
    }

    pub fn can_resume(&self, saved: &JournalState) -> bool {
        match self {
            Source::Local(v) => v.can_resume(saved),
            Source::Remote(r) => r.can_resume(saved),
        }
    }

    pub fn scan(
        &mut self,
        sink: &mut dyn RecordSink,
        progress: &(dyn Fn(u64, u64) + Sync),
    ) -> Result<JournalState, NtfsError> {
        match self {
            Source::Local(v) => v.scan(sink, progress),
            Source::Remote(r) => r.scan(sink, progress),
        }
    }

    pub fn watch(
        &self,
        start: JournalState,
        stop: &AtomicBool,
        on_batch: impl FnMut(Vec<Change>, JournalState),
    ) -> WatchEnd {
        match self {
            Source::Local(v) => v.watch(start, stop, on_batch),
            Source::Remote(r) => r.watch(start, stop, on_batch),
        }
    }
}
