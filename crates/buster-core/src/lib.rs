//! Buster core index. See docs/ADR-0001-architecture.md section 0.2 (D3, D4).

mod index;
pub mod kind;
mod snapshot;

pub use index::{
    ext_of, scope_key, Change, DupFile, DupGroup, DupOpts, DupResult, ExtStat, Facets, Generation,
    Index, OwnedRecord, Query, ScopeDelta, ScopeRules, ScopeState,
};
pub use snapshot::{Builder, Snapshot, NO_PARENT};

pub const ATTR_DIR: u32 = 0x10;

/// Input record from a platform backend. Names are borrowed; the builder copies them into the arena.
#[derive(Debug, Clone, Copy)]
pub struct FileRecord<'a> {
    pub volume: u8,
    pub file_id: u64,
    pub parent_id: u64,
    pub name: &'a str,
    pub size: u64,
    pub mtime: u64,
    pub ctime: u64,
    pub attrs: u32,
}

/// Where a scan puts the records it reads: the index `Builder`, or (in the background service) a stream to the app.
pub trait RecordSink {
    /// Returns false when the record was skipped (see `Builder::push`).
    fn push(&mut self, r: &FileRecord) -> bool;
}

impl RecordSink for Builder {
    fn push(&mut self, r: &FileRecord) -> bool {
        Builder::push(self, r)
    }
}

/// Append the case-folded form of `name` to `out`.
/// Invariant: output byte length equals input byte length, so the folded arena shares offsets with the
/// original arena. A char whose lowercase changes its UTF-8 length is left unchanged.
pub fn fold_into(name: &str, out: &mut Vec<u8>) {
    if name.is_ascii() {
        out.extend(name.bytes().map(|b| b.to_ascii_lowercase()));
        return;
    }
    for c in name.chars() {
        let mut lower = c.to_lowercase();
        let l = lower.next().unwrap_or(c);
        let ch = if lower.next().is_none() && l.len_utf8() == c.len_utf8() {
            l
        } else {
            c
        };
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }
}

pub fn fold(name: &str) -> Vec<u8> {
    let mut v = Vec::with_capacity(name.len());
    fold_into(name, &mut v);
    v
}
