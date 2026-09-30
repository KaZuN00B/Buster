//! Live index: immutable base snapshot + small overlay of changed files, published by RCU (ADR D4).
//! Readers call `Index::load()` (wait-free). One writer applies batches and compacts.

use crate::{fold, Builder, FileRecord, Snapshot, ATTR_DIR, NO_PARENT};
mod dups;
pub use dups::{DupFile, DupGroup, DupOpts, DupResult};

use arc_swap::ArcSwap;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Extension of a (folded) file name without the dot, if it has a non-empty one.
pub fn ext_of(name: &[u8]) -> Option<&[u8]> {
    let dot = name.iter().rposition(|&c| c == b'.')?;
    let e = &name[dot + 1..];
    (!e.is_empty()).then_some(e)
}

/// One row of the file-type catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtStat {
    /// Lowercase extension without the dot; empty for files without one.
    pub ext: String,
    pub count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone)]
pub struct OwnedRecord {
    pub volume: u8,
    pub file_id: u64,
    pub parent_id: u64,
    pub name: String,
    pub size: u64,
    pub mtime: u64,
    pub ctime: u64,
    pub attrs: u32,
}

impl OwnedRecord {
    fn as_ref(&self) -> FileRecord<'_> {
        FileRecord {
            volume: self.volume,
            file_id: self.file_id,
            parent_id: self.parent_id,
            name: &self.name,
            size: self.size,
            mtime: self.mtime,
            ctime: self.ctime,
            attrs: self.attrs,
        }
    }
}

/// All current names of one file id. Empty vec = file deleted.
pub type Change = ((u8, u64), Vec<OwnedRecord>);

/// Parsed query: whitespace-separated AND terms. A term with `\` or `/` is matched against the full path,
/// other terms against the file name. Case-insensitive substring.
#[derive(Clone)]
pub struct Query {
    name_terms: Vec<Vec<u8>>,
    path_terms: Vec<Vec<u8>>,
    /// Bitmask of `kind::bit(k)`; 0 matches every kind.
    kinds: u16,
    /// Folded extensions (no dot) that also pass the type filter, for user-defined file types.
    exts: Vec<Vec<u8>>,
    /// Size range in bytes (files only: folders never pass when a size bound is set).
    min_size: u64,
    max_size: u64,
    /// Modified-time range as Windows FILETIME.
    min_mtime: u64,
    max_mtime: u64,
}

impl Query {
    pub fn parse(s: &str) -> Query {
        let mut q = Query {
            name_terms: vec![],
            path_terms: vec![],
            kinds: 0,
            exts: Vec::new(),
            min_size: 0,
            max_size: u64::MAX,
            min_mtime: 0,
            max_mtime: u64::MAX,
        };
        for t in s.split_whitespace() {
            if t.contains(['\\', '/']) {
                q.path_terms.push(fold(&t.replace('/', "\\")));
            } else {
                q.name_terms.push(fold(t));
            }
        }
        q
    }

    pub fn with_kinds(mut self, mask: u16) -> Query {
        self.kinds = mask;
        self
    }

    /// Extra extensions ("epub", ".MOBI") accepted by the type filter. Empty or invalid entries are dropped.
    pub fn with_exts<S: AsRef<str>>(mut self, exts: &[S]) -> Query {
        self.exts = exts
            .iter()
            .map(|e| fold(e.as_ref().trim().trim_start_matches('.')))
            .filter(|e| !e.is_empty() && !e.contains(&b'.') && !e.contains(&0))
            .collect();
        self
    }

    /// Keep only files of at least `min` and at most `max` bytes.
    pub fn with_size_range(mut self, min: Option<u64>, max: Option<u64>) -> Query {
        self.min_size = min.unwrap_or(0);
        self.max_size = max.unwrap_or(u64::MAX);
        self
    }

    /// Keep only records modified in [after, before] (Windows FILETIME).
    pub fn with_modified_range(mut self, after: Option<u64>, before: Option<u64>) -> Query {
        self.min_mtime = after.unwrap_or(0);
        self.max_mtime = before.unwrap_or(u64::MAX);
        self
    }

    fn has_ranges(&self) -> bool {
        self.min_size > 0
            || self.max_size < u64::MAX
            || self.min_mtime > 0
            || self.max_mtime < u64::MAX
    }

    /// Type, size and date filters for record `i` of `s`.
    pub(crate) fn record_ok(&self, s: &Snapshot, i: u32) -> bool {
        let kind = s.kind[i as usize];
        if !self.type_ok(kind, s.folded_name(i)) {
            return false;
        }
        if self.min_size > 0 || self.max_size < u64::MAX {
            let size = s.size[i as usize];
            if kind == crate::kind::FOLDER || size < self.min_size || size > self.max_size {
                return false;
            }
        }
        if self.min_mtime > 0 || self.max_mtime < u64::MAX {
            let m = s.mtime[i as usize];
            if m < self.min_mtime || m > self.max_mtime {
                return false;
            }
        }
        true
    }

    /// True if there is no type restriction, or the record's kind bit or extension is selected.
    pub(crate) fn type_ok(&self, kind: u8, folded_name: &[u8]) -> bool {
        if self.kinds == 0 && self.exts.is_empty() {
            return true;
        }
        if self.kinds & crate::kind::bit(kind) != 0 {
            return true;
        }
        kind != crate::kind::FOLDER
            && ext_of(folded_name).is_some_and(|e| self.exts.iter().any(|x| x.as_slice() == e))
    }

    pub fn is_empty(&self) -> bool {
        self.name_terms.is_empty()
            && self.path_terms.is_empty()
            && self.kinds == 0
            && self.exts.is_empty()
            && !self.has_ranges()
    }

    /// No text terms: the result is "everything of these kinds", which can be listed in name order without scanning.
    pub fn is_listing(&self) -> bool {
        self.name_terms.is_empty() && self.path_terms.is_empty()
    }

    /// Longest name term drives the SIMD scan; the rest are verified per candidate.
    fn driver(&self) -> &[u8] {
        self.name_terms
            .iter()
            .max_by_key(|t| t.len())
            .map_or(&[], |t| t.as_slice())
    }
}

pub struct Generation {
    base: Arc<Snapshot>,
    overlay: Snapshot,
    /// Parent file id of each overlay record (overlay parents are resolved lazily across base+overlay).
    ov_parent: Vec<u64>,
    /// Bitset over base records superseded by the overlay.
    dead: Vec<u64>,
    pending_ids: usize,
}

impl Generation {
    fn nb(&self) -> u32 {
        self.base.len() as u32
    }

    fn is_dead(&self, i: u32) -> bool {
        self.dead[(i >> 6) as usize] >> (i & 63) & 1 != 0
    }

    /// Number of live records.
    pub fn len(&self) -> usize {
        self.base.len()
            - self
                .dead
                .iter()
                .map(|w| w.count_ones() as usize)
                .sum::<usize>()
            + self.overlay.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn pending_ids(&self) -> usize {
        self.pending_ids
    }

    fn parts(&self, g: u32) -> (&Snapshot, u32) {
        if g >= self.nb() {
            (&self.overlay, g - self.nb())
        } else {
            (&self.base, g)
        }
    }

    pub fn name(&self, g: u32) -> &str {
        let (s, i) = self.parts(g);
        s.name(i)
    }

    pub fn size(&self, g: u32) -> u64 {
        let (s, i) = self.parts(g);
        s.size[i as usize]
    }

    pub fn mtime(&self, g: u32) -> u64 {
        let (s, i) = self.parts(g);
        s.mtime[i as usize]
    }

    pub fn attrs(&self, g: u32) -> u32 {
        let (s, i) = self.parts(g);
        s.attrs[i as usize]
    }

    pub fn kind(&self, g: u32) -> u8 {
        let (s, i) = self.parts(g);
        s.kind[i as usize]
    }

    pub fn is_dir(&self, g: u32) -> bool {
        self.attrs(g) & ATTR_DIR != 0
    }

    pub fn ctime(&self, g: u32) -> u64 {
        let (s, i) = self.parts(g);
        s.ctime[i as usize]
    }

    pub fn volume(&self, g: u32) -> u8 {
        let (s, i) = self.parts(g);
        s.volume[i as usize]
    }

    pub fn file_id(&self, g: u32) -> u64 {
        let (s, i) = self.parts(g);
        s.file_id[i as usize]
    }

    fn find_dir(&self, volume: u8, id: u64) -> Option<u32> {
        if let Some(j) = self
            .overlay
            .lookup(volume, id)
            .find(|&j| self.overlay.attrs[j as usize] & ATTR_DIR != 0)
        {
            return Some(self.nb() + j);
        }
        self.base
            .lookup(volume, id)
            .find(|&j| self.base.attrs[j as usize] & ATTR_DIR != 0 && !self.is_dead(j))
    }

    fn parent_of(&self, g: u32) -> Option<u32> {
        if g >= self.nb() {
            let j = (g - self.nb()) as usize;
            let pid = self.ov_parent[j];
            if pid == self.overlay.file_id[j] {
                return None;
            }
            return self.find_dir(self.overlay.volume[j], pid);
        }
        let p = self.base.parent[g as usize];
        if p == NO_PARENT {
            None
        } else if self.is_dead(p) {
            // parent directory was renamed/moved: find its current record by id
            self.find_dir(self.base.volume[p as usize], self.base.file_id[p as usize])
        } else {
            Some(p)
        }
    }

    /// Full path, e.g. `C:\Users\Admin\file.txt`. Cycle-guarded.
    pub fn path(&self, mut g: u32) -> String {
        let mut parts: Vec<String> = Vec::new();
        for _ in 0..1024 {
            let name = self.name(g);
            match self.parent_of(g) {
                Some(p) => {
                    parts.push(name.to_string());
                    g = p;
                }
                None => {
                    let v = self.volume(g);
                    parts.push(if name == "." && v.is_ascii_alphabetic() {
                        format!("{}:", v as char)
                    } else {
                        name.to_string()
                    });
                    break;
                }
            }
        }
        parts.reverse();
        let mut p = parts.join("\\");
        if p.len() == 2 && p.ends_with(':') {
            p.push('\\');
        }
        p
    }

    /// Slow check of one candidate: kind, remaining name terms, and path terms via a full path rebuild.
    fn verify(&self, q: &Query, driver: &[u8], g: u32) -> bool {
        let (s, i) = self.parts(g);
        if !q.record_ok(s, i) {
            return false;
        }
        for t in &q.name_terms {
            if t.as_slice() != driver && !s.name_contains(i, t) {
                return false;
            }
        }
        if !q.path_terms.is_empty() {
            let p = fold(&self.path(g));
            for t in &q.path_terms {
                if memchr::memmem::find(&p, t).is_none() {
                    return false;
                }
            }
        }
        true
    }

    fn folded_name(&self, g: u32) -> &[u8] {
        let (s, i) = self.parts(g);
        s.folded_name(i)
    }

    /// Folded path of a directory, memoized per query so each directory is built once from its parent's path.
    fn dir_path(&self, g: u32, memo: &mut HashMap<u32, Rc<Vec<u8>>>, depth: u32) -> Rc<Vec<u8>> {
        if let Some(p) = memo.get(&g) {
            return p.clone();
        }
        let name = self.folded_name(g);
        let v = match self.parent_of(g) {
            Some(p) if depth < 512 => {
                let pp = self.dir_path(p, memo, depth + 1);
                let mut v = Vec::with_capacity(pp.len() + 1 + name.len());
                v.extend_from_slice(&pp);
                v.push(b'\\');
                v.extend_from_slice(name);
                v
            }
            _ => {
                let vol = self.volume(g);
                if name == b"." && vol.is_ascii_alphabetic() {
                    vec![vol.to_ascii_lowercase(), b':']
                } else {
                    name.to_vec()
                }
            }
        };
        let rc = Rc::new(v);
        memo.insert(g, rc.clone());
        rc
    }

    /// Pure path queries ("users\ .png") have no name term to drive the SIMD scan. Rebuilding every record's path
    /// costs seconds at 1M+ files, so precompute per directory (about 10% of records) whether each path term lies
    /// inside its path (bit t) or ends at its end so that the record name can complete it (bit 4+t). Per record the
    /// check is then O(1). Term T = A + "\" + Y matches record r under directory d iff
    /// path(d) contains T, or (path(d) ends with A and name(r) starts with Y).
    fn dir_flags(&self, q: &Query) -> Vec<u8> {
        let mut flags = vec![0u8; self.nb() as usize + self.overlay.len()];
        let mut memo = HashMap::new();
        for g in 0..flags.len() as u32 {
            let live_base = g < self.nb() && !self.is_dead(g);
            if !(live_base || g >= self.nb()) || !self.is_dir(g) {
                continue;
            }
            let path = self.dir_path(g, &mut memo, 0);
            for (t, term) in q.path_terms.iter().enumerate() {
                let cut = term.iter().rposition(|&c| c == b'\\').unwrap_or(0);
                if memchr::memmem::find(&path, term).is_some() {
                    flags[g as usize] |= 1 << t;
                }
                if path.ends_with(&term[..cut]) {
                    flags[g as usize] |= 1 << (4 + t);
                }
            }
        }
        flags
    }

    fn verify_flags(&self, q: &Query, flags: &[u8], g: u32) -> bool {
        let (s, i) = self.parts(g);
        if !q.record_ok(s, i) {
            return false;
        }
        let Some(p) = self.parent_of(g) else {
            return self.verify(q, &[], g); // roots and orphans: rare, use the exact path
        };
        let f = flags[p as usize];
        let name = self.folded_name(g);
        q.path_terms.iter().enumerate().all(|(t, term)| {
            let cut = term.iter().rposition(|&c| c == b'\\').unwrap_or(0);
            f >> t & 1 != 0 || (f >> (4 + t) & 1 != 0 && name.starts_with(&term[cut + 1..]))
        })
    }

    /// Up to 4 path terms can use the directory-flag fast path.
    fn path_only(&self, q: &Query) -> bool {
        q.name_terms.is_empty() && !q.path_terms.is_empty() && q.path_terms.len() <= 4
    }

    /// First `limit` matches, base records first then overlay. Ids are global (overlay offset by base len).
    pub fn search_first(&self, q: &Query, limit: usize) -> Vec<u32> {
        let d = q.driver();
        let nb = self.nb();
        let flags = self.path_only(q).then(|| self.dir_flags(q));
        let check = |g: u32| match &flags {
            Some(f) => self.verify_flags(q, f, g),
            None => self.verify(q, d, g),
        };
        let mut out = self
            .base
            .scan_first(d, limit, &|i| !self.is_dead(i) && check(i));
        if out.len() < limit {
            let more = self
                .overlay
                .scan_first(d, limit - out.len(), &|i| check(nb + i));
            out.extend(more.into_iter().map(|i| nb + i));
        }
        out
    }

    /// First `limit` records of a listing query (no text terms) in name order, ascending or descending, filtered by
    /// kind. Walks the precomputed sorted-name permutations of base and overlay and merges them: no scan, no sort.
    pub fn list_by_name(&self, q: &Query, desc: bool, limit: usize) -> Vec<u32> {
        let nb = self.nb();
        let kind_ok = |s: &Snapshot, i: u32| q.record_ok(s, i);
        let base: Box<dyn Iterator<Item = u32> + '_> = {
            let it = self.base.name_order().iter().copied();
            if desc {
                Box::new(it.rev())
            } else {
                Box::new(it)
            }
        };
        let ov: Box<dyn Iterator<Item = u32> + '_> = {
            let it = self.overlay.name_order().iter().copied();
            if desc {
                Box::new(it.rev())
            } else {
                Box::new(it)
            }
        };
        let mut base = base
            .filter(|&i| !self.is_dead(i) && kind_ok(&self.base, i))
            .peekable();
        let mut ov = ov
            .filter(|&i| kind_ok(&self.overlay, i))
            .map(|i| nb + i)
            .peekable();
        let mut out = Vec::with_capacity(limit.min(4096));
        while out.len() < limit {
            let take_base = match (base.peek(), ov.peek()) {
                (None, None) => break,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some(&a), Some(&b)) => {
                    let ord = self.folded_name(a).cmp(self.folded_name(b));
                    if desc {
                        ord.is_ge()
                    } else {
                        ord.is_le()
                    }
                }
            };
            out.push(if take_base { base.next() } else { ov.next() }.unwrap());
        }
        out
    }

    pub fn search_count(&self, q: &Query) -> usize {
        if q.is_empty() {
            return self.len();
        }
        let d = q.driver();
        let nb = self.nb();
        let flags = self.path_only(q).then(|| self.dir_flags(q));
        let check = |g: u32| match &flags {
            Some(f) => self.verify_flags(q, f, g),
            None => self.verify(q, d, g),
        };
        self.base.scan_count(d, &|i| !self.is_dead(i) && check(i))
            + self.overlay.scan_count(d, &|i| check(nb + i))
    }

    /// Push every live record of the volumes not in `drop` into `b`. Names are borrowed from this generation, so
    /// copying 1M+ records allocates no strings.
    pub fn push_live_except(&self, drop: &[u8], b: &mut Builder) {
        for g in 0..(self.nb() as usize + self.overlay.len()) as u32 {
            let v = self.volume(g);
            if (g < self.nb() && self.is_dead(g)) || drop.contains(&v) {
                continue;
            }
            let parent_id = self
                .parent_of(g)
                .map_or_else(|| self.file_id(g), |p| self.file_id(p));
            b.push(&FileRecord {
                volume: v,
                file_id: self.file_id(g),
                parent_id,
                name: self.name(g),
                size: self.size(g),
                mtime: self.mtime(g),
                ctime: self.ctime(g),
                attrs: self.attrs(g),
            });
        }
    }

    /// A new base snapshot of everything live in this generation, minus the volumes in `drop`, plus `add`.
    pub fn rebuild_with(&self, drop: &[u8], add: &[OwnedRecord]) -> Snapshot {
        let mut b = Builder::with_capacity(self.len() + add.len(), 24);
        self.push_live_except(drop, &mut b);
        for r in add {
            b.push(&r.as_ref());
        }
        b.finish()
    }

    /// File-type catalog: every extension with its file count and total bytes (folders excluded), most files first.
    pub fn extension_stats(&self) -> Vec<ExtStat> {
        let mut map: HashMap<Vec<u8>, (u64, u64)> = HashMap::new();
        for g in 0..(self.nb() as usize + self.overlay.len()) as u32 {
            if (g < self.nb() && self.is_dead(g)) || self.is_dir(g) {
                continue;
            }
            let key = ext_of(self.folded_name(g)).unwrap_or(&[]);
            let size = self.size(g);
            match map.get_mut(key) {
                Some(e) => {
                    e.0 += 1;
                    e.1 += size;
                }
                None => {
                    map.insert(key.to_vec(), (1, size));
                }
            }
        }
        let mut v: Vec<ExtStat> = map
            .into_iter()
            .map(|(k, (count, bytes))| ExtStat {
                ext: String::from_utf8_lossy(&k).into_owned(),
                count,
                bytes,
            })
            .collect();
        v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.ext.cmp(&b.ext)));
        v
    }

    pub fn heap_bytes(&self) -> usize {
        self.base.heap_bytes()
            + self.overlay.heap_bytes()
            + self.ov_parent.capacity() * 8
            + self.dead.capacity() * 8
    }

    fn collect_records(&self) -> Vec<OwnedRecord> {
        let mut v = Vec::with_capacity(self.len());
        for (s, dead) in [(&*self.base, true), (&self.overlay, false)] {
            for i in 0..s.len() as u32 {
                if dead && self.is_dead(i) {
                    continue;
                }
                let pid = if dead {
                    let p = s.parent[i as usize];
                    if p == NO_PARENT {
                        s.file_id[i as usize]
                    } else {
                        s.file_id[p as usize]
                    }
                } else {
                    self.ov_parent[i as usize]
                };
                v.push(OwnedRecord {
                    volume: s.volume[i as usize],
                    file_id: s.file_id[i as usize],
                    parent_id: pid,
                    name: s.name(i).to_string(),
                    size: s.size[i as usize],
                    mtime: s.mtime[i as usize],
                    ctime: s.ctime[i as usize],
                    attrs: s.attrs[i as usize],
                });
            }
        }
        v
    }
}

pub struct Index {
    cur: ArcSwap<Generation>,
    pending: Mutex<HashMap<(u8, u64), Vec<OwnedRecord>>>,
}

fn build_generation(
    base: Arc<Snapshot>,
    pending: &HashMap<(u8, u64), Vec<OwnedRecord>>,
) -> Generation {
    let mut dead = vec![0u64; base.len().div_ceil(64)];
    let mut b = Builder::with_capacity(pending.len(), 24);
    let mut ov_parent = Vec::new();
    for (&(vol, id), recs) in pending {
        for i in base.lookup(vol, id) {
            dead[(i >> 6) as usize] |= 1 << (i & 63);
        }
        for r in recs {
            if b.push(&r.as_ref()) {
                ov_parent.push(r.parent_id);
            }
        }
    }
    Generation {
        base,
        overlay: b.finish(),
        ov_parent,
        dead,
        pending_ids: pending.len(),
    }
}

impl Index {
    pub fn new(base: Snapshot) -> Index {
        let g = build_generation(Arc::new(base), &HashMap::new());
        Index {
            cur: ArcSwap::from_pointee(g),
            pending: Mutex::new(HashMap::new()),
        }
    }

    pub fn load(&self) -> Arc<Generation> {
        self.cur.load_full()
    }

    /// Replace all records of one volume (drive plugged in, rescanned or removed with an empty list) without
    /// touching the others. Holds the writer lock, so concurrent journal batches wait instead of being lost.
    pub fn replace_volume(&self, volume: u8, records: Vec<OwnedRecord>) {
        let mut pending = self.pending.lock().unwrap();
        let snap = self.cur.load().rebuild_with(&[volume], &records);
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(snap), &pending)));
    }

    /// `b` holds freshly scanned records for the volumes in `replace`; every other volume is carried over from the
    /// live index. Used when the NTFS volumes are rescanned while walked drives (USB, network) stay in place.
    pub fn rebase_builder(&self, mut b: Builder, replace: &[u8]) {
        let mut pending = self.pending.lock().unwrap();
        self.cur.load().push_live_except(replace, &mut b);
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(b.finish()), &pending)));
    }

    /// Replace everything with a freshly scanned snapshot (re-baseline after journal invalidation).
    pub fn rebase(&self, base: Snapshot) {
        let mut pending = self.pending.lock().unwrap();
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(base), &pending)));
    }

    /// Apply a batch and publish a new generation. Compacts when the overlay exceeds max(50k ids, 1% of base).
    /// ponytail: compaction runs on the calling (writer) thread; readers are never blocked, writers queue.
    pub fn apply(&self, changes: Vec<Change>) {
        let mut pending = self.pending.lock().unwrap();
        for (k, v) in changes {
            pending.insert(k, v);
        }
        let g = self.cur.load();
        let base = g.base.clone();
        let next = if pending.len() > (base.len() / 100).max(50_000) {
            let mut all = build_generation(base, &pending).collect_records();
            all.sort_unstable_by_key(|r| (r.volume, r.file_id));
            let mut b = Builder::with_capacity(all.len(), 24);
            for r in &all {
                b.push(&r.as_ref());
            }
            pending.clear();
            build_generation(Arc::new(b.finish()), &pending)
        } else {
            build_generation(base, &pending)
        };
        self.cur.store(Arc::new(next));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64, parent: u64, name: &str, attrs: u32) -> OwnedRecord {
        OwnedRecord {
            volume: b'C',
            file_id: id,
            parent_id: parent,
            name: name.into(),
            size: 1,
            mtime: 0,
            ctime: 0,
            attrs,
        }
    }

    fn base() -> Snapshot {
        let mut b = Builder::default();
        for r in [
            rec(5, 5, ".", ATTR_DIR),
            rec(10, 5, "Users", ATTR_DIR),
            rec(11, 10, "Admin", ATTR_DIR),
            rec(12, 11, "report.pdf", 0),
            rec(13, 11, "notes.txt", 0),
        ] {
            b.push(&r.as_ref());
        }
        b.finish()
    }

    fn names(g: &Generation, q: &str) -> Vec<String> {
        let mut v: Vec<String> = g
            .search_first(&Query::parse(q), 100)
            .iter()
            .map(|&i| g.name(i).to_string())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn create_delete_rename_and_dir_move() {
        let idx = Index::new(base());
        let g = idx.load();
        assert_eq!(g.len(), 5);
        assert_eq!(g.path(3), "C:\\Users\\Admin\\report.pdf");
        assert_eq!(names(&g, "report"), vec!["report.pdf"]);

        // create + delete + rename in one batch
        idx.apply(vec![
            ((b'C', 20), vec![rec(20, 11, "report2.pdf", 0)]),
            ((b'C', 13), vec![]),
            ((b'C', 12), vec![rec(12, 11, "renamed.pdf", 0)]),
        ]);
        let g = idx.load();
        assert_eq!(g.len(), 5);
        assert_eq!(names(&g, "report"), vec!["report2.pdf"]);
        assert_eq!(names(&g, "renamed"), vec!["renamed.pdf"]);
        assert!(names(&g, "notes").is_empty());
        assert_eq!(g.search_count(&Query::parse(".pdf")), 2);

        // rename dir Admin -> Bob: children (base) must follow via id re-lookup
        idx.apply(vec![((b'C', 11), vec![rec(11, 10, "Bob", ATTR_DIR)])]);
        let g = idx.load();
        let hit = g.search_first(&Query::parse("renamed"), 1)[0];
        assert_eq!(g.path(hit), "C:\\Users\\Bob\\renamed.pdf");
        let hit = g.search_first(&Query::parse("report2"), 1)[0];
        assert_eq!(g.path(hit), "C:\\Users\\Bob\\report2.pdf");
    }

    #[test]
    fn multi_term_and_path_terms() {
        let idx = Index::new(base());
        let g = idx.load();
        assert_eq!(names(&g, "rep pdf"), vec!["report.pdf"]);
        assert_eq!(names(&g, "rep txt"), Vec::<String>::new());
        assert_eq!(names(&g, "users\\admin\\ .pdf"), vec!["report.pdf"]);
        assert_eq!(names(&g, "nothere\\ .pdf"), Vec::<String>::new());
        assert_eq!(g.search_first(&Query::parse(""), 100).len(), 5);
    }

    #[test]
    fn path_only_fast_path_matches_exact_check() {
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 40), vec![rec(40, 11, "Project X", ATTR_DIR)]),
            ((b'C', 41), vec![rec(41, 40, "deep file.txt", 0)]),
            ((b'C', 11), vec![rec(11, 10, "Bob", ATTR_DIR)]), // rename dir: base children follow
        ]);
        let g = idx.load();
        for q in [
            "users\\",
            "users\\bob\\",
            "bob\\rep",
            "\\deep",
            "x\\deep",
            "users\\bob\\project x\\",
            "c:\\users",
            "nothing\\",
            "s\\b",
            "users\\ bob\\",
        ] {
            let query = Query::parse(q);
            let mut slow: Vec<u32> = (0..(g.len() as u32 + 10))
                .filter(|&i| {
                    i < g.nb() + g.overlay.len() as u32
                        && (i >= g.nb() || !g.is_dead(i))
                        && g.verify(&query, &[], i)
                })
                .collect();
            let mut fast = g.search_first(&query, 1000);
            slow.sort();
            fast.sort();
            assert_eq!(fast, slow, "query {q:?}");
            assert_eq!(g.search_count(&query), slow.len(), "count {q:?}");
        }
        assert_eq!(g.search_count(&Query::parse("x\\deep")), 1);
        assert_eq!(g.search_count(&Query::parse("users\\bob\\")), 4);
    }

    #[test]
    fn listing_in_name_order_across_base_and_overlay() {
        use crate::kind::*;
        let idx = Index::new(base());
        let names = |g: &Generation, m: u16, desc: bool| -> Vec<String> {
            g.list_by_name(&Query::parse("").with_kinds(m), desc, 100)
                .iter()
                .map(|&i| g.name(i).to_string())
                .collect()
        };
        let g = idx.load();
        assert_eq!(
            names(&g, 0, false),
            vec![".", "Admin", "notes.txt", "report.pdf", "Users"]
        );
        assert_eq!(
            names(&g, 0, true),
            vec!["Users", "report.pdf", "notes.txt", "Admin", "."]
        );
        assert_eq!(names(&g, bit(PDF), false), vec!["report.pdf"]);
        idx.apply(vec![
            ((b'C', 50), vec![rec(50, 11, "Apple.txt", 0)]),
            ((b'C', 13), vec![]),
            ((b'C', 12), vec![rec(12, 11, "zebra.pdf", 0)]),
        ]);
        let g = idx.load();
        assert_eq!(
            names(&g, 0, false),
            vec![".", "Admin", "Apple.txt", "Users", "zebra.pdf"]
        );
        assert_eq!(
            names(&g, 0, true),
            vec!["zebra.pdf", "Users", "Apple.txt", "Admin", "."]
        );
        assert_eq!(names(&g, bit(TEXT), false), vec!["Apple.txt"]);
        assert_eq!(g.search_count(&Query::parse("")), g.len());
        assert_eq!(g.list_by_name(&Query::parse(""), false, 2).len(), 2);
    }

    #[test]
    fn custom_extension_filter_and_catalog() {
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 60), vec![rec(60, 11, "novel.EPUB", 0)]),
            ((b'C', 61), vec![rec(61, 11, "story.mobi", 0)]),
            ((b'C', 62), vec![rec(62, 11, "v1.2", ATTR_DIR)]), // folder named like an extension
        ]);
        let g = idx.load();
        let q = |exts: &[&str]| Query::parse("").with_exts(exts);
        assert_eq!(g.search_count(&q(&["epub"])), 1);
        assert_eq!(g.search_count(&q(&[".EPUB", "mobi"])), 2);
        assert_eq!(
            g.search_count(&q(&["2"])),
            0,
            "folders never match by extension"
        );
        assert_eq!(g.list_by_name(&q(&["mobi", "epub"]), false, 10).len(), 2);
        // combined with a built-in kind: pdf kind OR epub extension
        let both = Query::parse("")
            .with_kinds(crate::kind::bit(crate::kind::PDF))
            .with_exts(&["epub"]);
        assert_eq!(g.search_count(&both), 2);
        let stats = g.extension_stats();
        let get = |e: &str| {
            stats
                .iter()
                .find(|s| s.ext == e)
                .map(|s| (s.count, s.bytes))
        };
        assert_eq!(get("pdf"), Some((1, 1)));
        assert_eq!(get("epub"), Some((1, 1)));
        assert!(get("2").is_none(), "folders excluded from the catalog");
    }

    #[test]
    fn replace_volume_adds_swaps_and_removes_one_drive() {
        let idx = Index::new(base());
        let usb = |n: u64, name: &str, parent: u64, attrs: u32| OwnedRecord {
            volume: b'E',
            ..rec(n, parent, name, attrs)
        };
        let files = vec![
            usb(5, ".", 5, ATTR_DIR),
            usb(100, "Photos", 5, ATTR_DIR),
            usb(101, "beach.jpg", 100, 0),
        ];
        idx.replace_volume(b'E', files);
        let g = idx.load();
        assert_eq!(g.len(), 5 + 3);
        let hit = g.search_first(&Query::parse("beach"), 1)[0];
        assert_eq!(g.path(hit), "E:\\Photos\\beach.jpg");
        assert_eq!(
            g.path(g.search_first(&Query::parse("report"), 1)[0]),
            "C:\\Users\\Admin\\report.pdf",
            "other drive intact"
        );
        // journal-style update on C: while E: exists
        idx.apply(vec![((b'C', 13), vec![])]);
        // the drive is rescanned: old records replaced
        idx.replace_volume(
            b'E',
            vec![usb(5, ".", 5, ATTR_DIR), usb(200, "new.txt", 5, 0)],
        );
        let g = idx.load();
        assert_eq!(g.len(), 4 + 2, "C lost notes.txt, E has 2 records");
        assert_eq!(g.search_count(&Query::parse("beach")), 0);
        assert_eq!(g.search_count(&Query::parse("new.txt")), 1);
        // unplugged: drive removed, C: unaffected
        idx.replace_volume(b'E', vec![]);
        let g = idx.load();
        assert_eq!(g.len(), 4);
        assert_eq!(g.search_count(&Query::parse("report")), 1);
    }

    #[test]
    fn rebase_builder_replaces_only_the_named_volumes() {
        let idx = Index::new(base());
        let usb = OwnedRecord {
            volume: b'E',
            ..rec(300, 5, "keep-me.txt", 0)
        };
        idx.replace_volume(
            b'E',
            vec![
                OwnedRecord {
                    volume: b'E',
                    ..rec(5, 5, ".", ATTR_DIR)
                },
                usb,
            ],
        );
        // C: is rescanned and now contains different files; E: must survive untouched
        let mut b = Builder::default();
        for r in [
            rec(5, 5, ".", ATTR_DIR),
            rec(10, 5, "Fresh", ATTR_DIR),
            rec(11, 10, "new.doc", 0),
        ] {
            b.push(&r.as_ref());
        }
        idx.rebase_builder(b, &[b'C']);
        let g = idx.load();
        assert_eq!(g.search_count(&Query::parse("keep-me")), 1);
        assert_eq!(
            g.search_count(&Query::parse("report")),
            0,
            "old C: content gone"
        );
        assert_eq!(
            g.path(g.search_first(&Query::parse("new.doc"), 1)[0]),
            "C:\\Fresh\\new.doc"
        );
        assert_eq!(
            g.path(g.search_first(&Query::parse("keep-me"), 1)[0]),
            "E:\\keep-me.txt"
        );
    }

    #[test]
    fn size_and_date_ranges() {
        let idx = Index::new(base());
        let mk = |id: u64, name: &str, size: u64, mtime: u64| OwnedRecord {
            size,
            mtime,
            ..rec(id, 11, name, 0)
        };
        idx.apply(vec![
            ((b'C', 70), vec![mk(70, "small.bin", 10, 100)]),
            ((b'C', 71), vec![mk(71, "mid.bin", 5_000, 200)]),
            ((b'C', 72), vec![mk(72, "big.bin", 9_000_000, 300)]),
        ]);
        let g = idx.load();
        let n = |q: Query| g.search_count(&q);
        assert_eq!(n(Query::parse("bin").with_size_range(Some(1_000), None)), 2);
        assert_eq!(
            n(Query::parse("bin").with_size_range(Some(1_000), Some(100_000))),
            1
        );
        assert_eq!(
            n(Query::parse("bin").with_modified_range(Some(150), Some(250))),
            1
        );
        assert_eq!(
            n(Query::parse("bin").with_modified_range(Some(250), None)),
            1
        );
        // folders have size 0 and never pass a size bound, but they pass a date bound
        assert_eq!(n(Query::parse("users").with_size_range(Some(1), None)), 0);
        assert_eq!(
            n(Query::parse("users").with_modified_range(None, Some(10))),
            1
        );
        // listing path honours ranges too
        let l = g.list_by_name(
            &Query::parse("").with_size_range(Some(1_000), None),
            false,
            10,
        );
        assert_eq!(
            l.iter().map(|&i| g.name(i).to_string()).collect::<Vec<_>>(),
            vec!["big.bin", "mid.bin"]
        );
    }

    #[test]
    fn kind_filter() {
        use crate::kind::*;
        let idx = Index::new(base());
        let g = idx.load();
        let q = |t: &str, m: u16| g.search_count(&Query::parse(t).with_kinds(m));
        assert_eq!(q("", bit(PDF)), 1);
        assert_eq!(q("", bit(FOLDER)), 3);
        assert_eq!(q("", bit(PDF) | bit(TEXT)), 2);
        assert_eq!(q("rep", bit(TEXT)), 0);
        assert_eq!(q("", 0), 5);
        idx.apply(vec![((b'C', 30), vec![rec(30, 11, "holiday.JPG", 0)])]);
        let g = idx.load();
        assert_eq!(g.search_count(&Query::parse("").with_kinds(bit(IMAGE))), 1);
    }

    #[test]
    fn compaction_keeps_state() {
        let idx = Index::new(base());
        let changes: Vec<Change> = (0..50_001u64)
            .map(|i| {
                (
                    (b'C', 1000 + i),
                    vec![rec(1000 + i, 11, &format!("f{i}.dat"), 0)],
                )
            })
            .collect();
        idx.apply(changes);
        let g = idx.load();
        assert_eq!(g.pending_ids(), 0, "compacted");
        assert_eq!(g.len(), 5 + 50_001);
        assert_eq!(g.search_count(&Query::parse(".dat")), 50_001);
        assert_eq!(
            g.path(g.search_first(&Query::parse("f7.dat"), 1)[0]),
            "C:\\Users\\Admin\\f7.dat"
        );
    }
}
