//! The saved index. One file holds a small JSON header, the index snapshot and the scope state, so the next start
//! can show every file immediately and then catch up from the USN journal instead of scanning again.
//!
//! Layout: `BUSTERIX` | format u32 | header length u64 | header JSON | snapshot | scope state | `ENDBUSTR`.
//! The header is checked before the large parts are read; any mismatch or damage means "no cache".

use buster_core::{ScopeRules, ScopeState, Snapshot};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

const MAGIC: &[u8; 8] = b"BUSTERIX";
const TRAILER: &[u8; 8] = b"ENDBUSTR";
/// Bump when the snapshot layout, the header or the scope state changes.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CachedVolume {
    /// ASCII drive letter.
    pub letter: u8,
    /// `mft` (journal cursor valid) or `walk`.
    pub method: String,
    /// Volume serial number: a different disk with the same letter must not reuse the cache.
    pub serial: u64,
    pub journal_id: u64,
    pub next_usn: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Header {
    pub app_version: String,
    /// Fingerprint of the scope rules the snapshot was built with.
    pub rules: u64,
    pub volumes: Vec<CachedVolume>,
    pub saved_unix: u64,
}

pub struct Loaded {
    pub header: Header,
    pub snapshot: Snapshot,
    pub scope: ScopeState,
}

/// Write atomically: a crash or power loss mid-write leaves the previous cache intact.
pub fn save(
    path: &Path,
    header: &Header,
    snapshot: &Snapshot,
    scope: &ScopeState,
) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut w = BufWriter::with_capacity(1 << 20, File::create(&tmp)?);
        let head = serde_json::to_vec(header).map_err(io::Error::other)?;
        w.write_all(MAGIC)?;
        w.write_all(&FORMAT.to_le_bytes())?;
        w.write_all(&(head.len() as u64).to_le_bytes())?;
        w.write_all(&head)?;
        snapshot.write_to(&mut w)?;
        scope.write_to(&mut w)?;
        w.write_all(TRAILER)?;
        w.flush()?;
        w.get_ref().sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// Read only the header (cheap), to decide whether the file is usable at all.
#[allow(dead_code)]
pub fn read_header(path: &Path) -> io::Result<Header> {
    let mut r = BufReader::new(File::open(path)?);
    header_from(&mut r)
}

fn header_from(r: &mut impl Read) -> io::Result<Header> {
    let mut m = [0u8; 8];
    r.read_exact(&mut m)?;
    let mut f = [0u8; 4];
    r.read_exact(&mut f)?;
    if &m != MAGIC || u32::from_le_bytes(f) != FORMAT {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a Buster index of this format",
        ));
    }
    let mut l = [0u8; 8];
    r.read_exact(&mut l)?;
    let n = u64::from_le_bytes(l) as usize;
    if n > (16 << 20) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "header too large",
        ));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    serde_json::from_slice(&buf).map_err(io::Error::other)
}

/// Load the whole cache if it was written by this version with the same scope rules.
pub fn load(path: &Path, app_version: &str, rules: &ScopeRules) -> io::Result<Loaded> {
    let mut r = BufReader::with_capacity(1 << 20, File::open(path)?);
    let header = header_from(&mut r)?;
    if header.app_version != app_version || header.rules != rules.fingerprint() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "built by another version or with other scope rules",
        ));
    }
    let snapshot = Snapshot::read_from(&mut r)?;
    let scope = ScopeState::read_from(rules, &mut r)?;
    let mut t = [0u8; 8];
    r.read_exact(&mut t)?;
    if &t != TRAILER {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete file",
        ));
    }
    Ok(Loaded {
        header,
        snapshot,
        scope,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use buster_core::{Builder, FileRecord};

    fn snap() -> Snapshot {
        let mut b = Builder::default();
        for (id, parent, name, attrs) in [
            (5u64, 5u64, ".", 0x10u32),
            (10, 5, "docs", 0x10),
            (11, 10, "a.txt", 0),
        ] {
            b.push(&FileRecord {
                volume: b'C',
                file_id: id,
                parent_id: parent,
                name,
                size: id,
                mtime: 1,
                ctime: 2,
                attrs,
            });
        }
        b.finish()
    }

    fn header(rules: &ScopeRules) -> Header {
        Header {
            app_version: "1.2.3".into(),
            rules: rules.fingerprint(),
            volumes: vec![CachedVolume {
                letter: b'C',
                method: "mft".into(),
                serial: 7,
                journal_id: 9,
                next_usn: 1234,
            }],
            saved_unix: 1,
        }
    }

    #[test]
    fn round_trip_and_rejections() {
        let dir = std::env::temp_dir().join(format!("buster_cache_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("index.bin");
        let rules = ScopeRules::default();
        let s = snap();
        save(&path, &header(&rules), &s, &ScopeState::new(&rules)).unwrap();
        assert!(
            !path.with_extension("tmp").exists(),
            "temp file is renamed away"
        );

        let l = load(&path, "1.2.3", &rules).unwrap();
        assert_eq!(l.snapshot.len(), 3);
        assert_eq!(l.header.volumes[0].next_usn, 1234);
        assert_eq!(read_header(&path).unwrap().app_version, "1.2.3");

        // another version, other scope rules, a truncated file and garbage are all "no cache"
        assert!(load(&path, "9.9.9", &rules).is_err());
        let other = ScopeRules {
            exclude: vec!["C:\\x".into()],
            ..Default::default()
        };
        assert!(load(&path, "1.2.3", &other).is_err());
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(&path, &bytes[..bytes.len() - 20]).unwrap();
        assert!(load(&path, "1.2.3", &rules).is_err());
        std::fs::write(&path, b"garbage").unwrap();
        assert!(load(&path, "1.2.3", &rules).is_err());
        assert!(load(&dir.join("missing.bin"), "1.2.3", &rules).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
