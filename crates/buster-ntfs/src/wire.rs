//! The messages between the app and the background service (see `service` and `remote`).
//!
//! One request per pipe connection, answered by a stream of frames. Everything is little-endian. The service decodes
//! requests from any local user, so decoding never trusts a length and never panics.

use crate::JournalState;
use buster_core::{Change, FileRecord, OwnedRecord};
use std::io::{self, Read, Write};

pub const MAGIC: &[u8; 4] = b"BSTR";
pub const VERSION: u16 = 1;
/// Largest frame or request either side accepts.
const MAX_FRAME: usize = 64 << 20;
/// Records per `Records` frame during a scan.
pub const BATCH: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub enum Request {
    Ping,
    /// Serial number and size of a volume, and whether a saved journal position can still be replayed.
    Info {
        letter: u8,
        saved: Option<JournalState>,
    },
    Scan {
        letter: u8,
    },
    Watch {
        letter: u8,
        start: JournalState,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Error(String),
    Pong(u16),
    Info {
        serial: u64,
        estimated: u64,
        resumable: bool,
    },
    /// Raw encoded records (`RecordWriter`), decoded with `decode_records`.
    Records(Vec<u8>),
    Progress {
        done: u64,
        total: u64,
    },
    ScanEnd(JournalState),
    Batch(Vec<Change>, JournalState),
    Heartbeat,
    /// `None`: stopped on request. `Some`: the journal is gone or unreadable; scan again.
    WatchEnd(Option<String>),
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, m.to_string())
}

struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.0.len() < n {
            return Err(bad("message too short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> io::Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn state(&mut self) -> io::Result<JournalState> {
        Ok(JournalState {
            journal_id: self.u64()?,
            next_usn: self.u64()? as i64,
        })
    }
    fn str(&mut self) -> io::Result<String> {
        let n = self.u16()? as usize;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| bad("name is not UTF-8"))
    }
}

fn put_state(v: &mut Vec<u8>, s: &JournalState) {
    v.extend(s.journal_id.to_le_bytes());
    v.extend(s.next_usn.to_le_bytes());
}

fn put_record(v: &mut Vec<u8>, volume: u8, r: &FileRecord) {
    let name = &r.name.as_bytes()[..r.name.len().min(u16::MAX as usize)];
    v.push(volume);
    v.extend(r.file_id.to_le_bytes());
    v.extend(r.parent_id.to_le_bytes());
    v.extend(r.size.to_le_bytes());
    v.extend(r.mtime.to_le_bytes());
    v.extend(r.ctime.to_le_bytes());
    v.extend(r.attrs.to_le_bytes());
    v.extend((name.len() as u16).to_le_bytes());
    v.extend(name);
}

/// Collects records for a `Records` frame.
#[derive(Default)]
pub struct RecordWriter {
    pub count: u32,
    pub bytes: Vec<u8>,
}

impl RecordWriter {
    pub fn push(&mut self, r: &FileRecord) {
        put_record(&mut self.bytes, r.volume, r);
        self.count += 1;
    }
    /// The frame payload so far (count, then the records), leaving the writer empty.
    pub fn take(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + self.bytes.len());
        out.extend(self.count.to_le_bytes());
        out.append(&mut self.bytes);
        self.count = 0;
        out
    }
}

fn get_record(c: &mut Cur, mut f: impl FnMut(&FileRecord)) -> io::Result<()> {
    let volume = c.u8()?;
    let (file_id, parent_id, size, mtime, ctime) =
        (c.u64()?, c.u64()?, c.u64()?, c.u64()?, c.u64()?);
    let attrs = c.u32()?;
    let name = c.str()?;
    f(&FileRecord {
        volume,
        file_id,
        parent_id,
        name: &name,
        size,
        mtime,
        ctime,
        attrs,
    });
    Ok(())
}

/// Call `f` for every record in a `Records` payload.
pub fn decode_records(payload: &[u8], mut f: impl FnMut(&FileRecord)) -> io::Result<()> {
    let mut c = Cur(payload);
    for _ in 0..c.u32()? {
        get_record(&mut c, &mut f)?;
    }
    Ok(())
}

fn put_owned(v: &mut Vec<u8>, r: &OwnedRecord) {
    put_record(
        v,
        r.volume,
        &FileRecord {
            volume: r.volume,
            file_id: r.file_id,
            parent_id: r.parent_id,
            name: &r.name,
            size: r.size,
            mtime: r.mtime,
            ctime: r.ctime,
            attrs: r.attrs,
        },
    );
}

pub fn encode_request(r: &Request) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend(MAGIC);
    v.extend(VERSION.to_le_bytes());
    match r {
        Request::Ping => v.extend([0, 0]),
        Request::Info { letter, saved } => {
            v.extend([1, *letter]);
            v.push(saved.is_some() as u8);
            put_state(
                &mut v,
                &saved.unwrap_or(JournalState {
                    journal_id: 0,
                    next_usn: 0,
                }),
            );
        }
        Request::Scan { letter } => v.extend([2, *letter]),
        Request::Watch { letter, start } => {
            v.extend([3, *letter]);
            put_state(&mut v, start);
        }
    }
    v
}

/// Read one request (the whole message is a single `write` on the client side, and short, so it is read in one go).
pub fn read_request(r: &mut impl Read) -> io::Result<Request> {
    let mut buf = [0u8; 64];
    let n = r.read(&mut buf)?;
    let mut c = Cur(&buf[..n]);
    if c.take(4)? != MAGIC {
        return Err(bad("not a Buster request"));
    }
    if c.u16()? != VERSION {
        return Err(bad("this service speaks a different version"));
    }
    let (op, letter) = (c.u8()?, c.u8()?);
    let valid = |l: u8| {
        l.is_ascii_uppercase()
            .then_some(l)
            .ok_or_else(|| bad("bad drive letter"))
    };
    Ok(match op {
        0 => Request::Ping,
        1 => {
            let has = c.u8()? != 0;
            let s = c.state()?;
            Request::Info {
                letter: valid(letter)?,
                saved: has.then_some(s),
            }
        }
        2 => Request::Scan {
            letter: valid(letter)?,
        },
        3 => Request::Watch {
            letter: valid(letter)?,
            start: c.state()?,
        },
        _ => return Err(bad("unknown request")),
    })
}

pub fn write_frame(w: &mut impl Write, f: &Frame) -> io::Result<()> {
    let mut body = Vec::new();
    let tag: u8 = match f {
        Frame::Error(m) => {
            body.extend(m.as_bytes());
            0
        }
        Frame::Pong(v) => {
            body.extend(v.to_le_bytes());
            1
        }
        Frame::Info {
            serial,
            estimated,
            resumable,
        } => {
            body.extend(serial.to_le_bytes());
            body.extend(estimated.to_le_bytes());
            body.push(*resumable as u8);
            2
        }
        Frame::Records(raw) => {
            body.extend(raw);
            3
        }
        Frame::Progress { done, total } => {
            body.extend(done.to_le_bytes());
            body.extend(total.to_le_bytes());
            4
        }
        Frame::ScanEnd(s) => {
            put_state(&mut body, s);
            5
        }
        Frame::Batch(changes, s) => {
            put_state(&mut body, s);
            body.extend((changes.len() as u32).to_le_bytes());
            for ((volume, id), records) in changes {
                body.push(*volume);
                body.extend(id.to_le_bytes());
                body.extend((records.len() as u32).to_le_bytes());
                for r in records {
                    put_owned(&mut body, r);
                }
            }
            6
        }
        Frame::Heartbeat => 7,
        Frame::WatchEnd(why) => {
            if let Some(m) = why {
                body.extend(m.as_bytes());
            }
            body.insert(0, why.is_some() as u8);
            8
        }
    };
    let mut out = Vec::with_capacity(5 + body.len());
    out.push(tag);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    w.write_all(&out)?;
    w.flush()
}

pub fn read_frame(r: &mut impl Read) -> io::Result<Frame> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes(head[1..5].try_into().unwrap()) as usize;
    if len > MAX_FRAME {
        return Err(bad("frame too large"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    let mut c = Cur(&body);
    Ok(match head[0] {
        0 => Frame::Error(String::from_utf8_lossy(&body).into_owned()),
        1 => Frame::Pong(c.u16()?),
        2 => Frame::Info {
            serial: c.u64()?,
            estimated: c.u64()?,
            resumable: c.u8()? != 0,
        },
        3 => Frame::Records(body),
        4 => Frame::Progress {
            done: c.u64()?,
            total: c.u64()?,
        },
        5 => Frame::ScanEnd(c.state()?),
        6 => {
            let state = c.state()?;
            let mut changes = Vec::new();
            for _ in 0..c.u32()? {
                let (volume, id) = (c.u8()?, c.u64()?);
                let mut records = Vec::new();
                for _ in 0..c.u32()? {
                    get_record(&mut c, |r| {
                        records.push(OwnedRecord {
                            volume: r.volume,
                            file_id: r.file_id,
                            parent_id: r.parent_id,
                            name: r.name.to_string(),
                            size: r.size,
                            mtime: r.mtime,
                            ctime: r.ctime,
                            attrs: r.attrs,
                        })
                    })?;
                }
                changes.push(((volume, id), records));
            }
            Frame::Batch(changes, state)
        }
        7 => Frame::Heartbeat,
        8 => {
            let has = c.u8()? != 0;
            Frame::WatchEnd(has.then(|| String::from_utf8_lossy(c.0).into_owned()))
        }
        _ => return Err(bad("unknown frame")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(name: &str, id: u64) -> OwnedRecord {
        OwnedRecord {
            volume: b'C',
            file_id: id,
            parent_id: 5,
            name: name.into(),
            size: 123,
            mtime: 9,
            ctime: 8,
            attrs: 0x20,
        }
    }

    #[test]
    fn requests_round_trip_and_bad_ones_are_refused() {
        let js = JournalState {
            journal_id: 7,
            next_usn: -3,
        };
        for r in [
            Request::Ping,
            Request::Info {
                letter: b'C',
                saved: None,
            },
            Request::Info {
                letter: b'D',
                saved: Some(js),
            },
            Request::Scan { letter: b'E' },
            Request::Watch {
                letter: b'C',
                start: js,
            },
        ] {
            let got = read_request(&mut &encode_request(&r)[..]).unwrap();
            assert_eq!(got, r);
        }
        let mut b = encode_request(&Request::Scan { letter: b'C' });
        b[6] = 9; // unknown operation
        assert!(read_request(&mut &b[..]).is_err());
        let mut b = encode_request(&Request::Scan { letter: b'C' });
        b[7] = b'1'; // not a drive letter
        assert!(read_request(&mut &b[..]).is_err());
        let mut b = encode_request(&Request::Ping);
        b[4] = 99; // another protocol version
        assert!(read_request(&mut &b[..]).is_err());
        assert!(read_request(&mut &b"nope"[..]).is_err());
        assert!(read_request(&mut &b""[..]).is_err());
        let short = &encode_request(&Request::Watch {
            letter: b'C',
            start: js,
        })[..12];
        assert!(read_request(&mut &short[..]).is_err(), "truncated");
    }

    #[test]
    fn frames_round_trip() {
        let js = JournalState {
            journal_id: 1,
            next_usn: 99,
        };
        let mut w = RecordWriter::default();
        for (i, n) in ["a.txt", "é ü 日本.md"].iter().enumerate() {
            w.push(&FileRecord {
                volume: b'D',
                file_id: i as u64,
                parent_id: 5,
                name: n,
                size: 1,
                mtime: 2,
                ctime: 3,
                attrs: 4,
            });
        }
        let frames = vec![
            Frame::Error("boom".into()),
            Frame::Pong(VERSION),
            Frame::Info {
                serial: 5,
                estimated: 6,
                resumable: true,
            },
            Frame::Records(w.take()),
            Frame::Progress { done: 1, total: 2 },
            Frame::ScanEnd(js),
            Frame::Batch(
                vec![
                    ((b'C', 40), vec![rec("x", 40), rec("y", 40)]),
                    ((b'C', 41), vec![]),
                ],
                js,
            ),
            Frame::Heartbeat,
            Frame::WatchEnd(None),
            Frame::WatchEnd(Some("journal gone".into())),
        ];
        let mut wire = Vec::new();
        for f in &frames {
            write_frame(&mut wire, f).unwrap();
        }
        let mut r = &wire[..];
        for f in &frames {
            assert_eq!(&read_frame(&mut r).unwrap(), f);
        }
        assert!(read_frame(&mut r).is_err(), "nothing left");
        let Frame::Records(raw) = &frames[3] else {
            unreachable!()
        };
        let mut names = Vec::new();
        decode_records(raw, |r| names.push((r.volume, r.name.to_string()))).unwrap();
        assert_eq!(
            names,
            [
                (b'D', "a.txt".to_string()),
                (b'D', "é ü 日本.md".to_string())
            ]
        );
    }

    #[test]
    fn garbage_frames_do_not_panic_or_allocate_wildly() {
        for tag in 0..12u8 {
            let mut f = vec![tag];
            f.extend(3u32.to_le_bytes());
            f.extend([1, 2, 3]);
            let _ = read_frame(&mut &f[..]);
        }
        let mut huge = vec![3u8];
        huge.extend(u32::MAX.to_le_bytes());
        assert!(read_frame(&mut &huge[..]).is_err());
        // a batch that claims more changes than it holds
        let mut f = vec![6u8];
        let mut body = Vec::new();
        body.extend([0u8; 16]);
        body.extend(1_000_000u32.to_le_bytes());
        f.extend((body.len() as u32).to_le_bytes());
        f.extend(body);
        assert!(read_frame(&mut &f[..]).is_err());
        assert!(decode_records(&[255, 255, 255, 255, 1], |_| {}).is_err());
    }
}
