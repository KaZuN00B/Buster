//! Live index: immutable base snapshot + small overlay of changed files, published by RCU (ADR D4).
//! Readers call `Index::load()` (wait-free). One writer applies batches and compacts.

use crate::{fold, Builder, FileRecord, Snapshot, ATTR_DIR, NO_PARENT};
mod dups;
mod scope;
pub use dups::{DupFile, DupGroup, DupOpts, DupResult};
pub use scope::{scope_key, ScopeDelta, ScopeRules, ScopeState};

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

#[derive(Debug, Clone, PartialEq)]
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

/// Search words: separated by whitespace, except inside double quotes, which keep a phrase together (the quotes are
/// dropped). An unclosed quote runs to the end. The flag says the word began with an unquoted `!` (dropped): "not".
fn split_terms(s: &str) -> Vec<(String, bool)> {
    let (mut out, mut cur, mut quoted, mut neg) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push((std::mem::take(&mut cur), neg));
                }
                neg = false;
            }
            '!' if cur.is_empty() && !quoted && !neg => neg = true,
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push((cur, neg));
    }
    out
}

/// One test on a case-folded file name, beyond a plain substring.
#[derive(Clone)]
enum Pred {
    /// `*` any run of characters, `?` one character; the whole name must match.
    Glob(Vec<u8>),
    Re(regex::bytes::Regex),
    /// `a|b`: any alternative (an empty list matches nothing).
    Any(Vec<Pred>),
    Sub(Vec<u8>),
}

impl Pred {
    fn of(folded: Vec<u8>) -> Pred {
        if folded.iter().any(|&c| c == b'*' || c == b'?') {
            Pred::Glob(folded)
        } else {
            Pred::Sub(folded)
        }
    }

    fn hit(&self, name: &[u8]) -> bool {
        match self {
            Pred::Glob(p) => glob(p, name),
            Pred::Re(r) => r.is_match(name),
            Pred::Any(v) => v.iter().any(|p| p.hit(name)),
            Pred::Sub(t) => memchr::memmem::find(name, t).is_some(),
        }
    }
}

/// Length in bytes of the UTF-8 character that starts with byte `b`.
fn char_len(b: u8) -> usize {
    match b {
        0xF0.. => 4,
        0xE0.. => 3,
        0xC0.. => 2,
        _ => 1,
    }
}

/// Shell-style match of the whole of `s` against pattern `p` (`*`, `?`); the last `*` seen is retried on a mismatch.
fn glob(p: &[u8], s: &[u8]) -> bool {
    let (mut pi, mut si, mut star, mut mark) = (0, 0, usize::MAX, 0);
    while si < s.len() {
        if pi < p.len() && p[pi] == b'*' {
            (star, mark, pi) = (pi, si, pi + 1);
        } else if pi < p.len() && p[pi] == b'?' {
            si = (si + char_len(s[si])).min(s.len());
            pi += 1;
        } else if pi < p.len() && p[pi] == s[si] {
            (pi, si) = (pi + 1, si + 1);
        } else if star != usize::MAX {
            mark = (mark + char_len(s[mark])).min(s.len());
            (pi, si) = (star + 1, mark);
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|&c| c == b'*')
}

/// `regex:pattern`, matched anywhere in the name, ignoring case. The error is the one line a person needs.
fn regex_pred(pattern: &str) -> Result<Pred, String> {
    regex::bytes::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .size_limit(1 << 20)
        .build()
        .map(Pred::Re)
        .map_err(|e| {
            let text = e.to_string();
            let line = text.lines().last().unwrap_or("").trim();
            format!("regex: {}", line.strip_prefix("error: ").unwrap_or(line))
        })
}

/// Where a set of matches lives, what it is and when it changed. Counts are exact; the lists are the biggest groups.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facets {
    pub total: usize,
    /// Folders that directly contain the most matches, with their full paths.
    pub folders: Vec<(String, usize)>,
    /// File kinds (see `kind`) with their counts, biggest first.
    pub kinds: Vec<(u8, usize)>,
    /// Calendar years of the last change, newest first.
    pub years: Vec<(i32, usize)>,
}

/// Calendar year of a Windows FILETIME (100 ns steps since 1601-01-01).
fn year_of(filetime: u64) -> i32 {
    // days since 1970-01-01, then Howard Hinnant's civil-from-days
    let z = (filetime / 864_000_000_000) as i64 - 134_774 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let month = (5 * doy + 2) / 153;
    (yoe + era * 400 + i64::from(month >= 10)) as i32
}

/// All current names of one file id. Empty vec = file deleted.
pub type Change = ((u8, u64), Vec<OwnedRecord>);

/// Parsed query: whitespace-separated AND terms. A term with `\` or `/` is matched against the full path,
/// other terms against the file name. Case-insensitive substring, except: `*` and `?` make the term a pattern for the
/// whole name, `a|b` accepts either, `regex:...` is a regular expression, and a leading `!` turns the term around.
#[derive(Clone)]
pub struct Query {
    /// Plain substrings of the name; the longest drives the scan, so a pattern, `|` or `regex:` term never lands here.
    name_terms: Vec<Vec<u8>>,
    path_terms: Vec<Vec<u8>>,
    /// Other things every name must satisfy, and things no name may satisfy.
    name_preds: Vec<Pred>,
    not_preds: Vec<Pred>,
    /// Path pieces the full path must not contain.
    not_path: Vec<Vec<u8>>,
    /// Why the search text could not be used as typed (a bad regular expression); such a query matches nothing.
    problem: Option<String>,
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
    /// Skip records with the hidden or system attribute.
    hide_hidden: bool,
    /// Created-time range as Windows FILETIME.
    min_ctime: u64,
    max_ctime: u64,
    /// Attribute bits that must all be set, of which at least one must be set (0 = no rule), and none of which may be set.
    attr_all: u32,
    attr_any: u32,
    attr_none: u32,
}

impl Query {
    pub fn parse(s: &str) -> Query {
        let mut q = Query {
            name_terms: vec![],
            path_terms: vec![],
            name_preds: vec![],
            not_preds: vec![],
            not_path: vec![],
            problem: None,
            kinds: 0,
            exts: Vec::new(),
            min_size: 0,
            max_size: u64::MAX,
            min_mtime: 0,
            max_mtime: u64::MAX,
            hide_hidden: false,
            min_ctime: 0,
            max_ctime: u64::MAX,
            attr_all: 0,
            attr_any: 0,
            attr_none: 0,
        };
        for (t, neg) in split_terms(s) {
            let pred = if t.get(..6).is_some_and(|h| h.eq_ignore_ascii_case("regex:")) {
                regex_pred(&t[6..]).unwrap_or_else(|e| {
                    q.problem = Some(e);
                    Pred::Any(vec![])
                })
            } else if t.contains(['\\', '/']) {
                let p = fold(&t.replace('/', "\\"));
                if neg {
                    &mut q.not_path
                } else {
                    &mut q.path_terms
                }
                .push(p);
                continue;
            } else {
                let mut alts: Vec<Pred> = t
                    .split('|')
                    .filter(|a| !a.is_empty())
                    .map(|a| Pred::of(fold(a)))
                    .collect();
                match (alts.len(), alts.pop()) {
                    (1, Some(Pred::Sub(w))) if !neg => {
                        q.name_terms.push(w);
                        continue;
                    }
                    (1, Some(one)) => one,
                    (_, last) => Pred::Any(alts.into_iter().chain(last).collect()),
                }
            };
            if neg {
                &mut q.not_preds
            } else {
                &mut q.name_preds
            }
            .push(pred);
        }
        q
    }

    /// Why the search text cannot be used as typed, if so (see the `regex:` term).
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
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

    /// Hide files and folders marked hidden or system (attribute bits 0x2 and 0x4).
    pub fn with_hide_hidden(mut self, hide: bool) -> Query {
        self.hide_hidden = hide;
        self
    }

    /// Keep only records created in [after, before] (Windows FILETIME).
    pub fn with_created_range(mut self, after: Option<u64>, before: Option<u64>) -> Query {
        self.min_ctime = after.unwrap_or(0);
        self.max_ctime = before.unwrap_or(u64::MAX);
        self
    }

    /// Attribute rules on the raw file attribute bits: all of `all`, at least one of `any` (0 = no rule), none of `none`.
    pub fn with_attrs(mut self, all: u32, any: u32, none: u32) -> Query {
        self.attr_all = all;
        self.attr_any = any;
        self.attr_none = none;
        self
    }

    /// Any restriction on a record beyond its name and path.
    fn has_record_filters(&self) -> bool {
        self.min_size > 0
            || self.max_size < u64::MAX
            || self.min_mtime > 0
            || self.max_mtime < u64::MAX
            || self.min_ctime > 0
            || self.max_ctime < u64::MAX
            || self.hide_hidden
            || self.attr_all != 0
            || self.attr_any != 0
            || self.attr_none != 0
    }

    /// Type, size and date filters for record `i` of `s`.
    pub(crate) fn record_ok(&self, s: &Snapshot, i: u32) -> bool {
        let a = s.attrs[i as usize];
        if (self.hide_hidden && a & 0x6 != 0)
            || a & self.attr_none != 0
            || a & self.attr_all != self.attr_all
            || (self.attr_any != 0 && a & self.attr_any == 0)
        {
            return false;
        }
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
        if self.min_ctime > 0 || self.max_ctime < u64::MAX {
            let c = s.ctime[i as usize];
            if c < self.min_ctime || c > self.max_ctime {
                return false;
            }
        }
        if !self.name_preds.is_empty() || !self.not_preds.is_empty() {
            let n = s.folded_name(i);
            if !self.name_preds.iter().all(|p| p.hit(n)) || self.not_preds.iter().any(|p| p.hit(n))
            {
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
        self.is_listing() && self.kinds == 0 && self.exts.is_empty() && !self.has_record_filters()
    }

    /// No text terms: the result is "everything of these kinds", which can be listed in name order without scanning.
    pub fn is_listing(&self) -> bool {
        self.name_terms.is_empty()
            && self.path_terms.is_empty()
            && self.name_preds.is_empty()
            && self.not_preds.is_empty()
            && self.not_path.is_empty()
    }

    /// Longest name term drives the SIMD scan; the rest are verified per candidate.
    fn driver(&self) -> &[u8] {
        self.name_terms
            .iter()
            .max_by_key(|t| t.len())
            .map_or(&[], |t| t.as_slice())
    }
}

/// Folders whose files are rarely what a person is looking for. They rank after everything else of the same match quality.
const RANK_SKIP_NAMES: [&str; 7] = [
    "node_modules",
    ".git",
    "__pycache__",
    ".cache",
    "$recycle.bin",
    "appdata",
    "system volume information",
];
const RANK_SKIP_ROOT: [&str; 5] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "recovery",
];

/// How well a case-folded `name` matches a case-folded `term`: 0 = the name without its extension is the term,
/// 1 = the name starts with it, 2 = it starts a word, 3 = it occurs inside a word.
fn match_class(name: &[u8], term: &[u8]) -> u8 {
    let stem = name
        .iter()
        .rposition(|&c| c == b'.')
        .filter(|&p| p > 0)
        .unwrap_or(name.len());
    if name == term || &name[..stem] == term {
        return 0;
    }
    let mut best = 3;
    for pos in memchr::memmem::find_iter(name, term) {
        let c = if pos == 0 {
            1
        } else if name[pos - 1] < 0x80 && !name[pos - 1].is_ascii_alphanumeric() {
            2
        } else {
            3
        };
        best = best.min(c);
        if best == 1 {
            break;
        }
    }
    best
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

    /// Relevance order for the matches `ids` of query `q`: match quality first, then files outside system and cache
    /// folders, shorter names (without the extension), newer files. Each entry packs its sort key above the id, so sorting the numbers
    /// sorts the matches (lower is better).
    pub fn rank(&self, q: &Query, ids: &[u32]) -> Vec<u64> {
        let skip: Vec<Vec<u8>> = RANK_SKIP_NAMES.iter().map(|s| fold(s)).collect();
        let root_skip: Vec<Vec<u8>> = RANK_SKIP_ROOT.iter().map(|s| fold(s)).collect();
        let mut memo = HashMap::new();
        ids.iter()
            .map(|&g| {
                let name = self.folded_name(g);
                let class = q
                    .name_terms
                    .iter()
                    .map(|t| match_class(name, t))
                    .max()
                    .unwrap_or(0);
                let system = self
                    .parent_of(g)
                    .is_some_and(|p| self.dir_skipped(p, &skip, &root_skip, &mut memo, 0));
                // days since 2000 (FILETIME counts 100 ns from 1601), capped at 16 bits
                let days = (self.mtime(g) / 864_000_000_000)
                    .saturating_sub(145_731)
                    .min(0xFFFF);
                let stem = name
                    .iter()
                    .rposition(|&c| c == b'.')
                    .filter(|&p| p > 0)
                    .unwrap_or(name.len());
                let key = (class as u64) << 25
                    | (system as u64) << 24
                    | (stem.min(255) as u64) << 16
                    | (0xFFFF - days);
                key << 32 | g as u64
            })
            .collect()
    }

    /// `ids` without the files inside folders that hold packages, caches and system files: the folders `rank` pushes
    /// down, plus the Rust, Python and Java package stores. Reading those for text is slow and rarely what anyone wants.
    pub fn without_noise_folders(&self, ids: Vec<u32>) -> Vec<u32> {
        let extra = [
            ".cargo",
            ".rustup",
            "site-packages",
            ".gradle",
            ".m2",
            ".npm",
        ];
        let skip: Vec<Vec<u8>> = RANK_SKIP_NAMES
            .iter()
            .chain(&extra)
            .map(|s| fold(s))
            .collect();
        let root_skip: Vec<Vec<u8>> = RANK_SKIP_ROOT.iter().map(|s| fold(s)).collect();
        let mut memo = HashMap::new();
        ids.into_iter()
            .filter(|&g| {
                !self
                    .parent_of(g)
                    .is_some_and(|p| self.dir_skipped(p, &skip, &root_skip, &mut memo, 0))
            })
            .collect()
    }

    /// The best `k` matches of `q` in `rank` order without ranking every match. The names that start with the first
    /// search word are the best matches (class 0 or 1), so when at least `k` of them satisfy the whole query they
    /// are exactly the top `k`. None when there are fewer: rank everything instead.
    pub fn rank_top(&self, q: &Query, k: usize) -> Option<Vec<u32>> {
        let first = q.name_terms.first()?;
        let prefix = std::str::from_utf8(first).ok()?;
        let nb = self.nb();
        let mut cand: Vec<u32> = self
            .base
            .prefix(prefix)
            .iter()
            .copied()
            .filter(|&i| !self.is_dead(i))
            .collect();
        cand.extend(
            (0..self.overlay.len() as u32)
                .filter(|&j| self.overlay.folded_name(j).starts_with(first))
                .map(|j| nb + j),
        );
        let driver = q.driver();
        cand.retain(|&g| self.verify(q, driver, g));
        let mut keys = self.rank(q, &cand);
        // the match class sits in bits 57 and 58 of a packed key
        if keys.iter().filter(|&&v| (v >> 57) & 3 <= 1).count() < k {
            return None;
        }
        keys.sort_unstable();
        Some(keys.into_iter().take(k).map(|v| v as u32).collect())
    }

    /// The record whose full path is `path` (ignoring case), if the index has it.
    pub fn find_path(&self, path: &str) -> Option<u32> {
        let p = path.trim().replace('/', "\\");
        let p = p.trim_end_matches('\\');
        let name = p.rsplit('\\').next().filter(|n| !n.is_empty())?;
        let q = Query::parse(&format!("\"{name}\" \"{p}\""));
        self.search_first(&q, 64)
            .into_iter()
            .find(|&g| self.path(g).eq_ignore_ascii_case(p))
    }

    /// The folders that hold the most files (all levels below them counted), biggest first, each with its path. A folder
    /// is left out when nearly all of it is one subfolder, because that subfolder says it better. Drive roots are left out.
    pub fn folder_weights(&self, top: usize) -> Vec<(String, usize)> {
        let mut sub: HashMap<u32, usize> = HashMap::new();
        for g in 0..(self.nb() as usize + self.overlay.len()) as u32 {
            if g < self.nb() && self.is_dead(g) {
                continue;
            }
            if let Some(p) = self.parent_of(g) {
                *sub.entry(p).or_default() += 1;
            }
        }
        // depth of every folder that has children, so the deepest are added to their parents first
        let mut depth: HashMap<u32, u32> = HashMap::new();
        let dirs: Vec<u32> = sub.keys().copied().collect();
        for &d in &dirs {
            let (mut chain, mut cur, mut known) = (Vec::new(), d, 0u32);
            loop {
                if let Some(&k) = depth.get(&cur) {
                    known = k;
                    break;
                }
                chain.push(cur);
                match self.parent_of(cur) {
                    Some(p) if chain.len() < 256 => cur = p,
                    _ => break,
                }
            }
            for (n, &c) in chain.iter().rev().enumerate() {
                depth.insert(c, known + n as u32 + 1);
            }
        }
        let mut order = dirs;
        order.sort_unstable_by_key(|d| std::cmp::Reverse(depth.get(d).copied().unwrap_or(0)));
        let mut biggest_child: HashMap<u32, usize> = HashMap::new();
        for &d in &order {
            let total = sub[&d];
            if let Some(p) = self.parent_of(d) {
                *sub.entry(p).or_default() += total;
                let b = biggest_child.entry(p).or_default();
                *b = (*b).max(total);
            }
        }
        let mut list: Vec<(u32, usize)> = sub
            .iter()
            .filter(|&(&d, &n)| {
                self.parent_of(d).is_some()
                    && (n - biggest_child.get(&d).copied().unwrap_or(0)) * 10 >= n
            })
            .map(|(&d, &n)| (d, n))
            .collect();
        list.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        list.into_iter()
            .take(top)
            .map(|(d, n)| (self.path(d), n))
            .collect()
    }

    /// The folders, kinds and years of the matches `ids`; at most `top` folders and years are listed.
    pub fn facets(&self, ids: &[u32], top: usize) -> Facets {
        let mut dirs: HashMap<u32, usize> = HashMap::new();
        let mut kinds = [0usize; 256];
        let mut years: HashMap<i32, usize> = HashMap::new();
        for &g in ids {
            if let Some(p) = self.parent_of(g) {
                *dirs.entry(p).or_default() += 1;
            }
            kinds[self.kind(g) as usize] += 1;
            let m = self.mtime(g);
            if m > 0 {
                *years.entry(year_of(m)).or_default() += 1;
            }
        }
        let mut dirs: Vec<(u32, usize)> = dirs.into_iter().collect();
        dirs.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut kinds: Vec<(u8, usize)> = (0..=255u8)
            .map(|k| (k, kinds[k as usize]))
            .filter(|&(_, c)| c > 0)
            .collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1));
        let mut years: Vec<(i32, usize)> = years.into_iter().collect();
        years.sort_unstable_by(|a, b| b.0.cmp(&a.0));
        years.truncate(top);
        Facets {
            total: ids.len(),
            folders: dirs
                .into_iter()
                .take(top)
                .map(|(g, c)| (self.path(g), c))
                .collect(),
            kinds,
            years,
        }
    }

    /// Number of live records per volume (drive letter).
    pub fn volume_counts(&self) -> HashMap<u8, u64> {
        let mut m: HashMap<u8, u64> = HashMap::new();
        for g in 0..(self.nb() as usize + self.overlay.len()) as u32 {
            if g < self.nb() && self.is_dead(g) {
                continue;
            }
            *m.entry(self.volume(g)).or_default() += 1;
        }
        m
    }

    /// Names of base records that start with `prefix` (test helper and simple prefix lookup).
    pub fn prefix_names(&self, prefix: &str) -> Vec<String> {
        self.base
            .prefix(prefix)
            .iter()
            .filter(|&&i| !self.is_dead(i))
            .map(|&i| self.base.name(i).to_string())
            .collect()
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
        if !q.path_terms.is_empty() || !q.not_path.is_empty() {
            let p = fold(&self.path(g));
            let has = |t: &Vec<u8>| memchr::memmem::find(&p, t).is_some();
            if !q.path_terms.iter().all(has) || q.not_path.iter().any(has) {
                return false;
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
        }) && (q.not_path.is_empty() || {
            let p = fold(&self.path(g));
            !q.not_path
                .iter()
                .any(|t| memchr::memmem::find(&p, t).is_some())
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

    /// The live state (base plus overlay) as one fresh snapshot, ready to be saved to disk.
    pub fn to_snapshot(&self) -> Snapshot {
        self.rebuild_with(&[], &[])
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
    /// With `scope`, the new records are filtered by the rules in the same atomic swap.
    pub fn replace_volume(
        &self,
        volume: u8,
        records: Vec<OwnedRecord>,
        scope: Option<&ScopeRules>,
    ) -> ScopeDelta {
        let mut pending = self.pending.lock().unwrap();
        let mut snap = self.cur.load().rebuild_with(&[volume], &records);
        let mut delta = ScopeDelta::default();
        if let Some(r) = scope.filter(|r| !r.is_default() && !records.is_empty()) {
            let g = build_generation(Arc::new(snap), &HashMap::new());
            let (b, d) = g.scoped(r, &[volume]);
            snap = b.finish();
            delta = d;
        }
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(snap), &pending)));
        delta
    }

    /// `b` holds freshly scanned records for the volumes in `replace`; every other volume is carried over from the
    /// live index. Used when the NTFS volumes are rescanned while walked drives (USB, network) stay in place.
    /// With `scope`, the rescanned volumes are filtered by the rules in the same atomic swap.
    pub fn rebase_builder(
        &self,
        mut b: Builder,
        replace: &[u8],
        scope: Option<&ScopeRules>,
    ) -> ScopeDelta {
        let mut pending = self.pending.lock().unwrap();
        self.cur.load().push_live_except(replace, &mut b);
        let mut snap = b.finish();
        let mut delta = ScopeDelta::default();
        if let Some(r) = scope.filter(|r| !r.is_default() && !replace.is_empty()) {
            let g = build_generation(Arc::new(snap), &HashMap::new());
            let (nb, d) = g.scoped(r, replace);
            snap = nb.finish();
            delta = d;
        }
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(snap), &pending)));
        delta
    }

    /// Apply scope rules to volumes that are already in the index (used by tests and when rules change).
    pub fn scope_in_place(&self, rules: &ScopeRules, volumes: &[u8]) -> ScopeDelta {
        let mut pending = self.pending.lock().unwrap();
        let (b, delta) = self.cur.load().scoped(rules, volumes);
        pending.clear();
        self.cur
            .store(Arc::new(build_generation(Arc::new(b.finish()), &pending)));
        delta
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
    fn patterns_alternatives_not_and_regex() {
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 30), vec![rec(30, 10, "report_final.pdf", 0)]),
            ((b'C', 31), vec![rec(31, 10, "Ünïcode.txt", 0)]),
        ]);
        let g = idx.load();
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(names(&g, "*.pdf"), v(&["report.pdf", "report_final.pdf"]));
        assert_eq!(
            names(&g, "rep*.pdf"),
            v(&["report.pdf", "report_final.pdf"])
        );
        assert_eq!(names(&g, "rep*"), v(&["report.pdf", "report_final.pdf"]));
        assert_eq!(names(&g, "report.p?f"), v(&["report.pdf"]));
        assert!(
            names(&g, "pdf*").is_empty(),
            "a pattern must match the whole name"
        );
        assert_eq!(
            names(&g, "?nïcode.txt"),
            v(&["Ünïcode.txt"]),
            "? is one character, not one byte"
        );
        assert_eq!(
            names(&g, "notes|report.pdf"),
            v(&["notes.txt", "report.pdf"])
        );
        assert_eq!(
            names(&g, "*.txt|*.pdf !final"),
            v(&["notes.txt", "report.pdf", "Ünïcode.txt"])
        );
        assert_eq!(names(&g, "rep !final"), v(&["report.pdf"]));
        assert_eq!(
            names(&g, "!rep"),
            v(&[".", "Admin", "Users", "notes.txt", "Ünïcode.txt"])
        );
        assert_eq!(names(&g, "!*.pdf !*.txt"), v(&[".", "Admin", "Users"]));
        assert!(Query::parse("!").is_empty(), "a lone ! is nothing");
        assert_eq!(names(&g, "regex:^rep.*l\\.pdf$"), v(&["report_final.pdf"]));
        assert_eq!(
            names(&g, "regex:^REPORT"),
            v(&["report.pdf", "report_final.pdf"]),
            "case is ignored"
        );
        assert_eq!(
            names(&g, "!regex:\\.(pdf|txt)$"),
            v(&[".", "Admin", "Users"])
        );
        assert_eq!(
            names(&g, "regex:\"^rep\" pdf"),
            v(&["report.pdf", "report_final.pdf"]),
            "regex and plain terms combine"
        );
        assert_eq!(names(&g, "users\\ !final .pdf"), v(&["report.pdf"]));
        assert_eq!(
            names(&g, "!users\\admin\\ .pdf"),
            v(&["report_final.pdf"]),
            "a path with ! leaves a folder out"
        );
        assert_eq!(
            names(&g, "users\\ !admin\\"),
            v(&["Admin", "report_final.pdf", "Ünïcode.txt"])
        );
        let bad = Query::parse("regex:(unclosed");
        assert!(bad.problem().unwrap().starts_with("regex:"));
        assert_eq!(
            g.search_count(&bad),
            0,
            "a broken expression matches nothing"
        );
        assert!(Query::parse("report !x").problem().is_none());
        assert_eq!(
            g.search_count(&Query::parse("!rep")),
            5,
            "counting agrees with listing"
        );
        // an exclamation mark inside quotes is part of the name
        let q = Query::parse("\"!x\"");
        assert!(q.not_preds.is_empty() && q.name_terms == vec![b"!x".to_vec()]);
    }

    #[test]
    fn facets_count_folders_kinds_and_years() {
        // 2020-06-15 and 2024-01-02 as FILETIMEs
        let ft = |days_since_1601: u64| days_since_1601 * 864_000_000_000;
        assert_eq!(year_of(ft(134_774)), 1970);
        assert_eq!(year_of(ft(134_774 + 18_428)), 2020); // 2020-06-15
        assert_eq!(year_of(ft(134_774 + 19_724)), 2024); // 2024-01-02
        assert_eq!(year_of(ft(134_774 + 19_722)), 2023); // 2023-12-31
        let idx = Index::new(base());
        let mk = |id: u64, parent: u64, name: &str, mtime: u64| OwnedRecord {
            mtime,
            ..rec(id, parent, name, 0)
        };
        idx.apply(vec![
            ((b'C', 50), vec![mk(50, 11, "a.pdf", ft(134_774 + 18_428))]),
            ((b'C', 51), vec![mk(51, 11, "b.pdf", ft(134_774 + 19_724))]),
            ((b'C', 52), vec![mk(52, 10, "c.jpg", ft(134_774 + 19_724))]),
            ((b'C', 53), vec![mk(53, 10, "d.pdf", 0)]),
        ]);
        let g = idx.load();
        let ids = g.search_first(&Query::parse("."), usize::MAX);
        let f = g.facets(&ids, 5);
        assert_eq!(f.total, ids.len());
        // report.pdf and notes.txt (base) + a.pdf and b.pdf (overlay) sit in Admin; c.jpg and d.pdf in Users
        assert_eq!(f.folders[0], ("C:\\Users\\Admin".to_string(), 4));
        assert_eq!(f.folders[1], ("C:\\Users".to_string(), 2));
        assert_eq!(
            f.years,
            vec![(2024, 2), (2020, 1)],
            "newest first, files without a date are left out"
        );
        let pdf = f.kinds.iter().find(|k| k.0 == crate::kind::PDF).unwrap();
        assert_eq!(pdf.1, 4, "report.pdf, a.pdf, b.pdf, d.pdf");
        assert!(
            f.kinds.windows(2).all(|w| w[0].1 >= w[1].1),
            "biggest first"
        );
    }

    #[test]
    fn find_path_and_folder_weights() {
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 60), vec![rec(60, 10, "Big", ATTR_DIR)]),
            ((b'C', 61), vec![rec(61, 60, "Deep", ATTR_DIR)]),
        ]);
        let files: Vec<Change> = (0..40u64)
            .map(|i| {
                (
                    (b'C', 100 + i),
                    vec![rec(100 + i, 61, &format!("f{i}.dat"), 0)],
                )
            })
            .chain((0..8u64).map(|i| {
                (
                    (b'C', 200 + i),
                    vec![rec(200 + i, 60, &format!("g{i}.dat"), 0)],
                )
            }))
            .collect();
        idx.apply(files);
        let g = idx.load();
        let hit = g.find_path("c:/users/ADMIN/report.pdf").unwrap();
        assert_eq!(g.name(hit), "report.pdf");
        assert!(g.find_path("C:\\Users\\Admin\\nothere.pdf").is_none());
        assert!(
            g.find_path("C:\\Users\\report.pdf").is_none(),
            "right name, wrong folder"
        );
        let w = g.folder_weights(10);
        // Deep holds 40 files; Big holds 8 of its own plus Deep's 41 (a folder and 40 files): not "mostly one subfolder"
        assert_eq!(w[0], ("C:\\Users\\Big".to_string(), 49));
        assert!(w
            .iter()
            .any(|(p, n)| p == "C:\\Users\\Big\\Deep" && *n == 40));
        assert!(w.iter().all(|(p, _)| p != "C:"), "drive roots are left out");
        // Users contains almost only Big, so Big is listed instead
        assert!(w.iter().all(|(p, _)| p != "C:\\Users"));
    }

    #[test]
    fn quotes_keep_a_phrase_together() {
        let words = |s: &str| {
            split_terms(s)
                .into_iter()
                .map(|(t, _)| t)
                .collect::<Vec<_>>()
        };
        assert_eq!(words("a  \"b c\" d"), vec!["a", "b c", "d"]);
        assert_eq!(
            split_terms("!a b !\"c d\" \"!e\""),
            vec![
                ("a".into(), true),
                ("b".into(), false),
                ("c d".into(), true),
                ("!e".into(), false)
            ]
        );
        assert_eq!(words("\"\\my docs\\\" x"), vec!["\\my docs\\", "x"]);
        assert_eq!(words("  \"open end"), vec!["open end"]);
        assert!(split_terms("\"\"  ").is_empty());
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 40), vec![rec(40, 11, "annual report.docx", 0)]),
            ((b'C', 41), vec![rec(41, 11, "report annual.docx", 0)]),
        ]);
        let g = idx.load();
        assert_eq!(
            names(&g, "annual report"),
            vec!["annual report.docx", "report annual.docx"],
            "two words, any order"
        );
        assert_eq!(
            names(&g, "\"annual report\""),
            vec!["annual report.docx"],
            "one phrase"
        );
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
        idx.replace_volume(b'E', files, None);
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
            None,
        );
        let g = idx.load();
        assert_eq!(g.len(), 4 + 2, "C lost notes.txt, E has 2 records");
        assert_eq!(g.search_count(&Query::parse("beach")), 0);
        assert_eq!(g.search_count(&Query::parse("new.txt")), 1);
        // unplugged: drive removed, C: unaffected
        idx.replace_volume(b'E', vec![], None);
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
            None,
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
        idx.rebase_builder(b, &[b'C'], None);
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
    fn snapshot_round_trips_through_bytes_and_rejects_damage() {
        let idx = Index::new(base());
        idx.apply(vec![
            ((b'C', 90), vec![rec(90, 11, "added later.txt", 0)]),
            ((b'C', 13), vec![]),
        ]);
        let snap = idx.load().to_snapshot();
        let mut bytes = Vec::new();
        snap.write_to(&mut bytes).unwrap();
        let back = Snapshot::read_from(&mut bytes.as_slice()).unwrap();
        let loaded = Index::new(back).load();
        assert_eq!(loaded.len(), snap.len());
        assert_eq!(
            loaded.path(loaded.search_first(&Query::parse("added later"), 1)[0]),
            "C:\\Users\\Admin\\added later.txt"
        );
        assert_eq!(
            loaded.search_count(&Query::parse("notes")),
            0,
            "deleted file stayed deleted"
        );
        assert_eq!(loaded.prefix_names("rep"), vec!["report.pdf"]);
        // truncated and corrupted files are errors, not panics
        assert!(Snapshot::read_from(&mut &bytes[..bytes.len() / 2]).is_err());
        let mut broken = bytes.clone();
        for b in broken.iter_mut().take(8) {
            *b = 0xFF; // the first array's length field
        }
        assert!(Snapshot::read_from(&mut broken.as_slice()).is_err());
        assert!(Snapshot::read_from(&mut &b""[..]).is_err());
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
    fn created_attribute_and_hidden_filters() {
        let idx = Index::new(base());
        let mk = |id: u64, name: &str, ctime: u64, attrs: u32| OwnedRecord {
            ctime,
            ..rec(id, 11, name, attrs)
        };
        idx.apply(vec![
            ((b'C', 80), vec![mk(80, "old.dat", 100, 0)]),
            ((b'C', 81), vec![mk(81, "new.dat", 300, 0x2)]), // hidden
            ((b'C', 82), vec![mk(82, "cloud.dat", 300, 0x40_0000)]), // recall on data access
            ((b'C', 83), vec![mk(83, "ro.dat", 200, 0x1 | 0x20)]), // read-only + archive
        ]);
        let g = idx.load();
        let n = |q: Query| g.search_count(&q);
        assert_eq!(n(Query::parse(".dat")), 4);
        assert_eq!(
            n(Query::parse(".dat").with_created_range(Some(150), None)),
            3
        );
        assert_eq!(
            n(Query::parse(".dat").with_created_range(None, Some(150))),
            1
        );
        let cloud = 0x40_0000 | 0x4_0000 | 0x1000;
        assert_eq!(
            n(Query::parse(".dat").with_attrs(0x1, 0, 0)),
            1,
            "read-only"
        );
        assert_eq!(
            n(Query::parse(".dat").with_attrs(0, cloud, 0)),
            1,
            "cloud-only"
        );
        assert_eq!(
            n(Query::parse(".dat").with_attrs(0, 0, cloud)),
            3,
            "on this PC"
        );
        assert_eq!(n(Query::parse(".dat").with_hide_hidden(true)), 3);
        // an otherwise empty query still honours the filters, in the count and in the name-order listing
        let all = n(Query::parse(""));
        assert_eq!(n(Query::parse("").with_hide_hidden(true)), all - 1);
        let listed = g.list_by_name(&Query::parse("").with_hide_hidden(true), false, 100);
        assert_eq!(listed.len(), all - 1);
    }

    #[test]
    fn rank_top_is_exactly_the_head_of_the_full_ranking() {
        let mut b = Builder::default();
        for r in [
            rec(5, 5, ".", ATTR_DIR),
            rec(10, 5, "Users", ATTR_DIR),
            rec(11, 10, "me", ATTR_DIR),
        ] {
            b.push(&r.as_ref());
        }
        // deterministic pseudo-random names built from a few words, so every match class occurs often
        let words = [
            "report", "reports", "port", "re", "ort", "notes", "my", "final", "x",
        ];
        let (mut seed, mut id) = (12345u64, 100u64);
        for _ in 0..4000 {
            let mut name = String::new();
            for _ in 0..(1 + seed % 3) {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                name.push_str(words[(seed >> 33) as usize % words.len()]);
                name.push_str(["_", " ", "-", ""][(seed >> 20) as usize % 4]);
            }
            name.push_str(["", ".pdf", ".txt"][(seed >> 40) as usize % 3]);
            let mtime = (145_731 + (seed >> 45) % 3000) * 864_000_000_000;
            b.push(
                &OwnedRecord {
                    mtime,
                    ..rec(id, 11, &name, 0)
                }
                .as_ref(),
            );
            id += 1;
        }
        let idx = Index::new(b.finish());
        // some live changes on top, so the overlay path is covered too
        idx.apply(vec![
            ((b'C', 9000), vec![rec(9000, 11, "report", 0)]),
            ((b'C', 9001), vec![rec(9001, 11, "reportx.pdf", 0)]),
            ((b'C', 100), vec![]),
        ]);
        let g = idx.load();
        let mut fast = 0;
        for text in [
            "re",
            "rep",
            "report",
            "port",
            "report pdf",
            "re final",
            "x",
            "zzz",
            "notes txt",
        ] {
            let q = Query::parse(text);
            let all = g.search_first(&q, usize::MAX);
            let mut full = g.rank(&q, &all);
            full.sort_unstable();
            for k in [1, 5, 20, 200] {
                if let Some(top) = g.rank_top(&q, k) {
                    fast += 1;
                    let want: Vec<u32> = full.iter().take(k).map(|v| *v as u32).collect();
                    assert_eq!(top, want, "query {text:?}, k {k}");
                }
            }
        }
        assert!(fast > 10, "the fast path applies often: {fast}");
        // no word to start from, or too few starting with it: no shortcut
        assert!(g.rank_top(&Query::parse("\\users\\"), 5).is_none());
        assert!(g.rank_top(&Query::parse("zzz"), 5).is_none());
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
