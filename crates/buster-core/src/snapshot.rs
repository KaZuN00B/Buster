use crate::{fold_into, FileRecord, ATTR_DIR};
use memchr::memmem::Finder;
use rayon::prelude::*;

pub const NO_PARENT: u32 = u32::MAX;
const EMPTY: u32 = u32::MAX;
/// Records per scan chunk (~1.6 MB of names at 25 B/name).
const CHUNK: usize = 64 * 1024;

/// Immutable struct-of-arrays index. Names live in two parallel arenas (original, case-folded) that
/// share offsets; each name is followed by a NUL so a match can never span two records.
pub struct Snapshot {
    pub file_id: Vec<u64>,
    pub parent: Vec<u32>,
    pub size: Vec<u64>,
    pub mtime: Vec<u64>,
    pub ctime: Vec<u64>,
    pub attrs: Vec<u32>,
    pub name_off: Vec<u32>,
    pub name_len: Vec<u16>,
    pub volume: Vec<u8>,
    /// File kind (see `kind`), one byte per record.
    pub kind: Vec<u8>,
    names: Vec<u8>,
    folded: Vec<u8>,
    /// Record indexes sorted by folded name.
    by_name: Vec<u32>,
    /// Open-addressing table of record indexes keyed by (volume, file_id). Duplicates allowed (hard links).
    table: Vec<u32>,
}

#[derive(Default)]
pub struct Builder {
    file_id: Vec<u64>,
    parent_id: Vec<u64>,
    size: Vec<u64>,
    mtime: Vec<u64>,
    ctime: Vec<u64>,
    attrs: Vec<u32>,
    name_off: Vec<u32>,
    name_len: Vec<u16>,
    volume: Vec<u8>,
    kind: Vec<u8>,
    names: Vec<u8>,
    folded: Vec<u8>,
}

impl Builder {
    pub fn with_capacity(n: usize, avg_name: usize) -> Self {
        Builder {
            file_id: Vec::with_capacity(n),
            parent_id: Vec::with_capacity(n),
            size: Vec::with_capacity(n),
            mtime: Vec::with_capacity(n),
            ctime: Vec::with_capacity(n),
            attrs: Vec::with_capacity(n),
            name_off: Vec::with_capacity(n),
            name_len: Vec::with_capacity(n),
            volume: Vec::with_capacity(n),
            kind: Vec::with_capacity(n),
            names: Vec::with_capacity(n * (avg_name + 1)),
            folded: Vec::with_capacity(n * (avg_name + 1)),
        }
    }

    pub fn len(&self) -> usize {
        self.file_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.file_id.is_empty()
    }

    /// Returns false (record skipped) for names that are empty, contain NUL, exceed u16, or would
    /// overflow the u32 arena offset.
    pub fn push(&mut self, r: &FileRecord) -> bool {
        let b = r.name.as_bytes();
        if b.is_empty()
            || b.len() > u16::MAX as usize
            || b.contains(&0)
            || self.names.len() + b.len() + 1 >= u32::MAX as usize
        {
            return false;
        }
        self.file_id.push(r.file_id);
        self.parent_id.push(r.parent_id);
        self.size.push(r.size);
        self.mtime.push(r.mtime);
        self.ctime.push(r.ctime);
        self.attrs.push(r.attrs);
        self.volume.push(r.volume);
        self.kind
            .push(crate::kind::kind_of(r.name, r.attrs & ATTR_DIR != 0));
        self.name_off.push(self.names.len() as u32);
        self.name_len.push(b.len() as u16);
        self.names.extend_from_slice(b);
        self.names.push(0);
        fold_into(r.name, &mut self.folded);
        self.folded.push(0);
        true
    }

    pub fn finish(mut self) -> Snapshot {
        let n = self.file_id.len();
        assert!(n < u32::MAX as usize);
        let cap = ((n as u64 * 10 / 7) + 1).next_power_of_two().max(16) as usize;
        let mut table = vec![EMPTY; cap];
        for i in 0..n {
            insert(&mut table, self.volume[i], self.file_id[i], i as u32);
        }
        let (volume, file_id, attrs) = (&self.volume, &self.file_id, &self.attrs);
        let parent: Vec<u32> = self
            .parent_id
            .par_iter()
            .enumerate()
            .map(|(i, &pid)| {
                if pid == file_id[i] {
                    return NO_PARENT; // NTFS root points at itself
                }
                probe(&table, volume[i], pid, file_id, volume)
                    .find(|&j| attrs[j as usize] & ATTR_DIR != 0)
                    .unwrap_or(NO_PARENT)
            })
            .collect();
        let folded = &self.folded;
        let (off, len) = (&self.name_off, &self.name_len);
        let key = |i: u32| {
            let o = off[i as usize] as usize;
            &folded[o..o + len[i as usize] as usize]
        };
        let mut by_name: Vec<u32> = (0..n as u32).collect();
        by_name.par_sort_unstable_by(|&a, &b| key(a).cmp(key(b)));
        self.file_id.shrink_to_fit();
        self.size.shrink_to_fit();
        self.mtime.shrink_to_fit();
        self.ctime.shrink_to_fit();
        self.attrs.shrink_to_fit();
        self.name_off.shrink_to_fit();
        self.name_len.shrink_to_fit();
        self.volume.shrink_to_fit();
        self.kind.shrink_to_fit();
        self.names.shrink_to_fit();
        self.folded.shrink_to_fit();
        Snapshot {
            file_id: self.file_id,
            parent,
            size: self.size,
            mtime: self.mtime,
            ctime: self.ctime,
            attrs: self.attrs,
            name_off: self.name_off,
            name_len: self.name_len,
            volume: self.volume,
            kind: self.kind,
            names: self.names,
            folded: self.folded,
            by_name,
            table,
        }
    }
}

fn hash(volume: u8, id: u64) -> usize {
    let x = (id ^ ((volume as u64) << 56)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (x ^ (x >> 32)) as usize
}

fn insert(table: &mut [u32], volume: u8, id: u64, idx: u32) {
    let mask = table.len() - 1;
    let mut h = hash(volume, id) & mask;
    while table[h] != EMPTY {
        h = (h + 1) & mask;
    }
    table[h] = idx;
}

/// Candidates with matching (volume, id), in probe order.
fn probe<'a>(
    table: &'a [u32],
    volume: u8,
    id: u64,
    ids: &'a [u64],
    vols: &'a [u8],
) -> impl Iterator<Item = u32> + 'a {
    let mask = table.len() - 1;
    let mut h = hash(volume, id) & mask;
    std::iter::from_fn(move || loop {
        let e = table[h];
        if e == EMPTY {
            return None;
        }
        h = (h + 1) & mask;
        if ids[e as usize] == id && vols[e as usize] == volume {
            return Some(e);
        }
    })
}

/// Largest array accepted when reading a saved index (guards against a corrupt length field).
const MAX_ITEMS: usize = 1 << 31;

fn bad(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

fn put<T: bytemuck::NoUninit>(w: &mut impl std::io::Write, v: &[T]) -> std::io::Result<()> {
    w.write_all(&(v.len() as u64).to_le_bytes())?;
    w.write_all(bytemuck::cast_slice(v))
}

fn get<T: bytemuck::Pod>(r: &mut impl std::io::Read) -> std::io::Result<Vec<T>> {
    let mut l = [0u8; 8];
    r.read_exact(&mut l)?;
    let n = u64::from_le_bytes(l) as usize;
    if n > MAX_ITEMS {
        return Err(bad("array too long"));
    }
    let mut v = vec![T::zeroed(); n];
    r.read_exact(bytemuck::cast_slice_mut(&mut v))?;
    Ok(v)
}

impl Snapshot {
    /// Write every column in native (little-endian) byte order, so a saved index loads back without re-sorting or
    /// re-hashing. Only valid on the machine architecture that wrote it, which is how the cache file is used.
    pub fn write_to(&self, w: &mut impl std::io::Write) -> std::io::Result<()> {
        put(w, &self.file_id)?;
        put(w, &self.parent)?;
        put(w, &self.size)?;
        put(w, &self.mtime)?;
        put(w, &self.ctime)?;
        put(w, &self.attrs)?;
        put(w, &self.name_off)?;
        put(w, &self.name_len)?;
        put(w, &self.volume)?;
        put(w, &self.kind)?;
        put(w, &self.names)?;
        put(w, &self.folded)?;
        put(w, &self.by_name)?;
        put(w, &self.table)
    }

    /// Read what `write_to` wrote and check it is internally consistent, so a truncated or damaged file is
    /// rejected instead of causing out-of-bounds reads later.
    pub fn read_from(r: &mut impl std::io::Read) -> std::io::Result<Snapshot> {
        let s = Snapshot {
            file_id: get(r)?,
            parent: get(r)?,
            size: get(r)?,
            mtime: get(r)?,
            ctime: get(r)?,
            attrs: get(r)?,
            name_off: get(r)?,
            name_len: get(r)?,
            volume: get(r)?,
            kind: get(r)?,
            names: get(r)?,
            folded: get(r)?,
            by_name: get(r)?,
            table: get(r)?,
        };
        s.validate()?;
        Ok(s)
    }

    fn validate(&self) -> std::io::Result<()> {
        let n = self.file_id.len();
        let cols = [
            self.parent.len(),
            self.size.len(),
            self.mtime.len(),
            self.ctime.len(),
            self.attrs.len(),
            self.name_off.len(),
            self.name_len.len(),
            self.volume.len(),
            self.kind.len(),
            self.by_name.len(),
        ];
        if n >= u32::MAX as usize
            || cols.iter().any(|&c| c != n)
            || self.names.len() != self.folded.len()
        {
            return Err(bad("column lengths differ"));
        }
        if !self.table.len().is_power_of_two() || self.table.len() < n {
            return Err(bad("bad hash table"));
        }
        let arena = self.names.len();
        let ok_off = (0..n).all(|i| self.name_off[i] as usize + self.name_len[i] as usize <= arena);
        let ok_idx = |v: &[u32], allow: u32| v.iter().all(|&x| (x as usize) < n || x == allow);
        if !ok_off
            || !ok_idx(&self.parent, NO_PARENT)
            || !self.by_name.iter().all(|&x| (x as usize) < n)
        {
            return Err(bad("index out of range"));
        }
        if !ok_idx(&self.table, EMPTY) {
            return Err(bad("hash table out of range"));
        }
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.file_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.file_id.is_empty()
    }

    pub fn name(&self, i: u32) -> &str {
        let o = self.name_off[i as usize] as usize;
        std::str::from_utf8(&self.names[o..o + self.name_len[i as usize] as usize]).unwrap_or("")
    }

    /// Record indexes sorted by folded name.
    pub(crate) fn name_order(&self) -> &[u32] {
        &self.by_name
    }

    pub(crate) fn folded_name(&self, i: u32) -> &[u8] {
        let o = self.name_off[i as usize] as usize;
        &self.folded[o..o + self.name_len[i as usize] as usize]
    }

    pub fn lookup(&self, volume: u8, file_id: u64) -> impl Iterator<Item = u32> + '_ {
        probe(&self.table, volume, file_id, &self.file_id, &self.volume)
    }

    /// Full path by walking the parent chain. Cycle-guarded; orphans end at their last known ancestor.
    pub fn path(&self, mut i: u32) -> String {
        let mut parts: Vec<&str> = Vec::new();
        for _ in 0..4096 {
            parts.push(self.name(i));
            let p = self.parent[i as usize];
            if p == NO_PARENT {
                break;
            }
            i = p;
        }
        parts.reverse();
        parts.join("\\")
    }

    /// Records whose folded name starts with the folded `prefix`, in name order.
    pub fn prefix(&self, prefix: &str) -> &[u32] {
        let p = crate::fold(prefix);
        let lo = self
            .by_name
            .partition_point(|&i| self.folded_name(i) < p.as_slice());
        let hi = lo + self.by_name[lo..].partition_point(|&i| self.folded_name(i).starts_with(&p));
        &self.by_name[lo..hi]
    }

    /// First `limit` records (in record order) whose name contains `needle` (case-insensitive).
    pub fn substring_first(&self, needle: &str, limit: usize) -> Vec<u32> {
        self.scan_first(&crate::fold(needle), limit, &|_| true)
    }

    /// Total number of records whose name contains `needle`.
    pub fn substring_count(&self, needle: &str) -> usize {
        self.scan_count(&crate::fold(needle), &|_| true)
    }

    /// `folded` is an already case-folded needle; empty matches every record. Only records for which `keep`
    /// returns true are emitted. Scans windows of chunks in parallel, stopping at the first window that fills the page.
    pub fn scan_first(
        &self,
        folded: &[u8],
        limit: usize,
        keep: &(dyn Fn(u32) -> bool + Sync),
    ) -> Vec<u32> {
        if folded.contains(&0) || limit == 0 {
            return Vec::new();
        }
        let f = Finder::new(folded);
        let bounds = self.chunk_bounds();
        let window = rayon::current_num_threads() * 2;
        let mut out = Vec::with_capacity(limit.min(4096));
        for group in bounds.chunks(window) {
            let parts: Vec<Vec<u32>> = group
                .par_iter()
                .map(|&(a, b)| {
                    let mut v = Vec::new();
                    self.scan_chunk(&f, a, b, |r| {
                        if keep(r) {
                            v.push(r);
                        }
                        v.len() < limit
                    });
                    v
                })
                .collect();
            for p in parts {
                out.extend(p);
                if out.len() >= limit {
                    out.truncate(limit);
                    return out;
                }
            }
        }
        out
    }

    pub fn scan_count(&self, folded: &[u8], keep: &(dyn Fn(u32) -> bool + Sync)) -> usize {
        if folded.contains(&0) {
            return 0;
        }
        let f = Finder::new(folded);
        self.chunk_bounds()
            .par_iter()
            .map(|&(a, b)| {
                let mut c = 0;
                self.scan_chunk(&f, a, b, |r| {
                    c += keep(r) as usize;
                    true
                });
                c
            })
            .sum()
    }

    /// True if the folded name of record `i` contains the folded needle.
    pub fn name_contains(&self, i: u32, folded: &[u8]) -> bool {
        folded.is_empty() || memchr::memmem::find(self.folded_name(i), folded).is_some()
    }

    fn chunk_bounds(&self) -> Vec<(usize, usize)> {
        let n = self.len();
        (0..n)
            .step_by(CHUNK)
            .map(|a| (a, (a + CHUNK).min(n)))
            .collect()
    }

    /// Calls `emit(record)` for each record in [a, b) containing the needle; stops when `emit` returns false.
    fn scan_chunk(&self, f: &Finder, a: usize, b: usize, mut emit: impl FnMut(u32) -> bool) {
        if f.needle().is_empty() {
            for r in a..b {
                if !emit(r as u32) {
                    return;
                }
            }
            return;
        }
        let base = self.name_off[a] as usize;
        let end = if b == self.len() {
            self.folded.len()
        } else {
            self.name_off[b] as usize
        };
        let hay = &self.folded[base..end];
        let offs = &self.name_off[a..b];
        let mut cur = 0;
        while let Some(p) = f.find(&hay[cur..]) {
            let abs = (base + cur + p) as u32;
            let k = offs.partition_point(|&o| o <= abs) - 1;
            if !emit((a + k) as u32) {
                return;
            }
            cur = if a + k + 1 == b {
                return;
            } else {
                offs[k + 1] as usize - base
            };
        }
    }

    /// Exact heap bytes held by the index (capacity, not just length).
    pub fn heap_bytes(&self) -> usize {
        self.file_id.capacity() * 8
            + self.parent.capacity() * 4
            + self.size.capacity() * 8
            + self.mtime.capacity() * 8
            + self.ctime.capacity() * 8
            + self.attrs.capacity() * 4
            + self.name_off.capacity() * 4
            + self.name_len.capacity() * 2
            + self.volume.capacity()
            + self.kind.capacity()
            + self.names.capacity()
            + self.folded.capacity()
            + self.by_name.capacity() * 4
            + self.table.capacity() * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec<'a>(id: u64, parent: u64, name: &'a str, attrs: u32) -> FileRecord<'a> {
        FileRecord {
            volume: 0,
            file_id: id,
            parent_id: parent,
            name,
            size: id,
            mtime: 0,
            ctime: 0,
            attrs,
        }
    }

    fn sample() -> Snapshot {
        let mut b = Builder::default();
        b.push(&rec(5, 5, ".", ATTR_DIR));
        b.push(&rec(10, 5, "Users", ATTR_DIR));
        b.push(&rec(11, 10, "Admin", ATTR_DIR));
        b.push(&rec(12, 11, "Report_Final.PDF", 0));
        b.push(&rec(13, 11, "report_draft.txt", 0));
        b.push(&rec(14, 11, "Ünïcode Straße.md", 0));
        b.push(&rec(15, 99, "orphan.bin", 0)); // parent missing
        assert!(!b.push(&rec(16, 5, "", 0)));
        assert!(!b.push(&rec(17, 5, "a\0b", 0)));
        b.finish()
    }

    #[test]
    fn paths_and_parents() {
        let s = sample();
        assert_eq!(s.len(), 7);
        assert_eq!(s.path(3), ".\\Users\\Admin\\Report_Final.PDF");
        assert_eq!(s.parent[6], NO_PARENT);
        assert_eq!(s.lookup(0, 12).collect::<Vec<_>>(), vec![3]);
    }

    #[test]
    fn substring_case_insensitive_and_unicode() {
        let s = sample();
        assert_eq!(s.substring_first("REPORT", 10), vec![3, 4]);
        assert_eq!(s.substring_count("report"), 2);
        assert_eq!(s.substring_first("ünïcode", 10), vec![5]);
        assert_eq!(s.substring_first("pdf", 1), vec![3]);
        assert!(s.substring_first("a.b", 10).is_empty());
        assert!(s.substring_first("zzz", 10).is_empty());
    }

    #[test]
    fn match_never_spans_records() {
        let mut b = Builder::default();
        b.push(&rec(1, 1, "ab", 0));
        b.push(&rec(2, 1, "cd", 0));
        let s = b.finish();
        assert!(s.substring_first("bc", 10).is_empty());
    }

    #[test]
    fn multiple_hits_in_one_name_count_once_and_chunks_align() {
        let mut b = Builder::default();
        let n = CHUNK * 2 + 17;
        for i in 0..n {
            let name = if i % 1000 == 0 {
                "xx_xx_xx".to_string()
            } else {
                format!("f{i}")
            };
            b.push(&rec(i as u64 + 1, 0, &name, 0));
        }
        let s = b.finish();
        let expect = (0..n).filter(|i| i % 1000 == 0).count();
        assert_eq!(s.substring_count("xx"), expect);
        let first = s.substring_first("xx", usize::MAX);
        assert_eq!(first.len(), expect);
        assert!(first.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(s.substring_first("xx", 3), vec![0, 1000, 2000]);
    }

    #[test]
    fn prefix_range() {
        let s = sample();
        let p: Vec<&str> = s.prefix("report").iter().map(|&i| s.name(i)).collect();
        assert_eq!(p, vec!["report_draft.txt", "Report_Final.PDF"]);
        assert!(s.prefix("nothing").is_empty());
    }
}
