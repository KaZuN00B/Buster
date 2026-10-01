//! Index scope: which folders are indexed. "Only these folders", "never these folders", folder names to skip at any
//! depth, and names to skip directly under a drive root. Applied to whole volumes when they are scanned
//! (`Generation::scoped`) and to live change batches (`ScopeState::filter_changes`) so excluded folders stay out.

use super::*;
use std::collections::HashSet;
use std::io;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeRules {
    /// Index only these folders (absolute paths such as `D:\Projects`). Empty means everything.
    pub include: Vec<String>,
    /// Never index these folders (absolute paths).
    pub exclude: Vec<String>,
    /// Never index a folder with one of these names, at any depth (`node_modules`).
    pub skip_names: Vec<String>,
    /// Never index a folder with one of these names directly under a drive root (`windows`).
    pub skip_root_names: Vec<String>,
}

/// Lowercase, forward slashes to backslashes, no trailing backslash: `C:/Users/Me/` becomes `c:\users\me`.
fn norm_path(p: &str) -> Vec<u8> {
    let mut s = fold(p.trim().replace('/', "\\").as_str());
    while s.last() == Some(&b'\\') {
        s.pop();
    }
    s
}

impl ScopeRules {
    pub fn is_default(&self) -> bool {
        self.include.is_empty()
            && self.exclude.is_empty()
            && self.skip_names.is_empty()
            && self.skip_root_names.is_empty()
    }

    /// Drive letters (upper case) that have at least one include root.
    pub fn include_volumes(&self) -> Vec<u8> {
        let mut v: Vec<u8> = self
            .include
            .iter()
            .filter_map(|p| p.trim().bytes().next())
            .map(|b| b.to_ascii_uppercase())
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Why these rules keep `path` out of the index, in words; None when they allow it. `is_dir` says whether the
    /// last part of the path is a folder (a skipped name only skips folders).
    pub fn why_skipped(&self, path: &str, is_dir: bool) -> Option<String> {
        let p = norm_path(path);
        let under = |root: &[u8]| {
            p == root || (p.len() > root.len() && p.starts_with(root) && p[root.len()] == b'\\')
        };
        if let Some(e) = self.exclude.iter().find(|e| under(&norm_path(e))) {
            return Some(format!("it is inside the folder you excluded, {e}"));
        }
        let parts: Vec<&[u8]> = p.split(|&c| c == b'\\').collect(); // drive, folder, folder, ..., item
        for (i, part) in parts.iter().enumerate().skip(1) {
            let is_folder = i + 1 < parts.len() || is_dir;
            if !is_folder {
                continue;
            }
            if let Some(n) = self.skip_names.iter().find(|n| fold(n).as_slice() == *part) {
                return Some(format!("a folder named {n} is skipped by your rules"));
            }
            if i == 1 {
                if let Some(n) = self
                    .skip_root_names
                    .iter()
                    .find(|n| fold(n).as_slice() == *part)
                {
                    return Some(format!(
                        "{n} at the top of a drive is skipped by your rules"
                    ));
                }
            }
        }
        if !self.include.is_empty()
            && !self.include.iter().any(|i| under(&norm_path(i)))
            && !(is_dir
                && self.include.iter().any(|i| {
                    let r = norm_path(i);
                    r.len() > p.len() && r.starts_with(&p) && r[p.len()] == b'\\'
                }))
        {
            return Some("it is not inside any of the folders you chose to index".into());
        }
        None
    }

    /// Stable hash used to tell whether a saved index was built with the same rules.
    pub fn fingerprint(&self) -> u64 {
        let mut parts: Vec<Vec<u8>> = Vec::new();
        for (tag, list) in [
            (b'i', &self.include),
            (b'e', &self.exclude),
            (b'n', &self.skip_names),
            (b'r', &self.skip_root_names),
        ] {
            let mut l: Vec<Vec<u8>> = list.iter().map(|p| norm_path(p)).collect();
            l.sort();
            for x in l {
                let mut t = vec![tag];
                t.extend(x);
                parts.push(t);
            }
        }
        parts.sort();
        parts.iter().fold(0xcbf2_9ce4_8422_2325u64, |mut h, p| {
            for &b in p.iter().chain(&[0]) {
                h ^= b as u64;
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            h
        })
    }
}

/// Packed key of a record: drive letter in the top byte, file id below.
pub fn scope_key(volume: u8, id: u64) -> u64 {
    ((volume as u64) << 56) | (id & 0x00FF_FFFF_FFFF_FFFF)
}

/// What a scoping pass learned about the directories of some volumes.
#[derive(Debug, Clone, Default)]
pub struct ScopeDelta {
    pub volumes: Vec<u8>,
    pub excluded: Vec<u64>,
    pub included: Vec<u64>,
    pub ancestors: Vec<u64>,
}

/// Directory knowledge needed to filter live changes without resolving full paths.
#[derive(Debug, Clone, Default)]
pub struct ScopeState {
    skip_names: Vec<Vec<u8>>,
    skip_root_names: Vec<Vec<u8>>,
    include_vols: HashSet<u8>,
    include_mode: bool,
    excluded: HashSet<u64>,
    included: HashSet<u64>,
    ancestors: HashSet<u64>,
}

const ROOT_ID: u64 = 5;

impl ScopeState {
    pub fn new(rules: &ScopeRules) -> ScopeState {
        ScopeState {
            skip_names: rules.skip_names.iter().map(|s| fold(s)).collect(),
            skip_root_names: rules.skip_root_names.iter().map(|s| fold(s)).collect(),
            include_vols: rules.include_volumes().into_iter().collect(),
            include_mode: !rules.include.is_empty(),
            ..Default::default()
        }
    }

    /// Replace what is known about the delta's volumes.
    pub fn absorb(&mut self, d: ScopeDelta) {
        let gone: HashSet<u8> = d.volumes.iter().copied().collect();
        for set in [&mut self.excluded, &mut self.included, &mut self.ancestors] {
            set.retain(|k| !gone.contains(&((k >> 56) as u8)));
        }
        self.excluded.extend(d.excluded);
        self.included.extend(d.included);
        self.ancestors.extend(d.ancestors);
    }

    /// Drop everything known about one volume (it was unplugged or switched off).
    pub fn forget(&mut self, volume: u8) {
        self.absorb(ScopeDelta {
            volumes: vec![volume],
            ..Default::default()
        });
    }

    fn is_dir(r: &OwnedRecord) -> bool {
        r.attrs & ATTR_DIR != 0
    }

    /// Classify new directories among `changes` (parents may come after their children, so repeat until stable).
    fn learn(&mut self, changes: &[Change]) {
        let dirs: Vec<&OwnedRecord> = changes
            .iter()
            .flat_map(|(_, r)| r.iter())
            .filter(|r| Self::is_dir(r))
            .collect();
        let mut pending: Vec<&OwnedRecord> = dirs;
        for _ in 0..8 {
            let before = pending.len();
            pending.retain(|r| {
                let (me, parent) = (
                    scope_key(r.volume, r.file_id),
                    scope_key(r.volume, r.parent_id),
                );
                let name = fold(&r.name);
                let skipped = self.skip_names.contains(&name)
                    || (r.parent_id == ROOT_ID && self.skip_root_names.contains(&name));
                let known_parent = self.excluded.contains(&parent)
                    || self.included.contains(&parent)
                    || self.ancestors.contains(&parent)
                    || r.parent_id == ROOT_ID;
                if self.excluded.contains(&me)
                    || self.included.contains(&me)
                    || self.ancestors.contains(&me)
                {
                    return false;
                }
                if skipped || self.excluded.contains(&parent) {
                    self.excluded.insert(me);
                    return false;
                }
                if self.included.contains(&parent) {
                    self.included.insert(me);
                    return false;
                }
                // a new directory under an ancestor or a plain folder: nothing to remember unless it can matter
                !known_parent
            });
            if pending.len() == before {
                break;
            }
        }
    }

    /// Drop changes for records outside the scope. Deletions always pass.
    pub fn filter_changes(&mut self, changes: Vec<Change>) -> Vec<Change> {
        self.learn(&changes);
        changes
            .into_iter()
            .filter_map(|(k, recs)| {
                if recs.is_empty() {
                    return Some((k, recs));
                }
                let keep: Vec<OwnedRecord> = recs.into_iter().filter(|r| self.allows(r)).collect();
                // a file whose names all left the scope must be removed from the index if it was there
                Some((k, keep))
            })
            .collect()
    }

    fn allows(&self, r: &OwnedRecord) -> bool {
        let (me, parent) = (
            scope_key(r.volume, r.file_id),
            scope_key(r.volume, r.parent_id),
        );
        if self.excluded.contains(&me) || self.excluded.contains(&parent) {
            return false;
        }
        if Self::is_dir(r) {
            let name = fold(&r.name);
            if self.skip_names.contains(&name)
                || (r.parent_id == ROOT_ID && self.skip_root_names.contains(&name))
            {
                return false;
            }
        }
        if self.include_mode {
            if !self.include_vols.contains(&r.volume.to_ascii_uppercase()) {
                return false;
            }
            return self.included.contains(&parent)
                || self.ancestors.contains(&me)
                || self.included.contains(&me);
        }
        true
    }

    /// Persist the directory sets (the rules themselves are stored by the caller).
    pub fn write_to(&self, w: &mut impl io::Write) -> io::Result<()> {
        for set in [&self.excluded, &self.included, &self.ancestors] {
            let v: Vec<u64> = set.iter().copied().collect();
            w.write_all(&(v.len() as u64).to_le_bytes())?;
            w.write_all(bytemuck::cast_slice(&v))?;
        }
        Ok(())
    }

    pub fn read_from(rules: &ScopeRules, r: &mut impl io::Read) -> io::Result<ScopeState> {
        let mut s = ScopeState::new(rules);
        for set in [&mut s.excluded, &mut s.included, &mut s.ancestors] {
            let mut l = [0u8; 8];
            r.read_exact(&mut l)?;
            let n = u64::from_le_bytes(l) as usize;
            if n > (1 << 28) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "scope set too long",
                ));
            }
            let mut v = vec![0u64; n];
            r.read_exact(bytemuck::cast_slice_mut(&mut v))?;
            set.extend(v);
        }
        Ok(s)
    }
}

impl Generation {
    /// Rebuild this generation keeping only what the rules allow on the volumes in `only` (other volumes pass
    /// through untouched). Returns the new records and what was learned about the directories.
    pub(crate) fn scoped(&self, rules: &ScopeRules, only: &[u8]) -> (Builder, ScopeDelta) {
        let inc: Vec<Vec<u8>> = rules.include.iter().map(|p| norm_path(p)).collect();
        let exc: Vec<Vec<u8>> = rules.exclude.iter().map(|p| norm_path(p)).collect();
        let skip: Vec<Vec<u8>> = rules.skip_names.iter().map(|s| fold(s)).collect();
        let root_skip: Vec<Vec<u8>> = rules.skip_root_names.iter().map(|s| fold(s)).collect();
        let include_vols = rules.include_volumes();
        let include_mode = !rules.include.is_empty();
        let under = |path: &[u8], root: &[u8]| {
            path == root
                || (path.len() > root.len() && path.starts_with(root) && path[root.len()] == b'\\')
        };
        let total = self.nb() as usize + self.overlay.len();

        #[derive(Clone, Copy, Default)]
        struct Cls {
            excluded: bool,
            included: bool,
            ancestor: bool,
        }
        let mut cls: HashMap<u32, Cls> = HashMap::new();
        let (mut memo_path, mut memo_skip) = (HashMap::new(), HashMap::new());
        let mut delta = ScopeDelta {
            volumes: only.to_vec(),
            ..Default::default()
        };
        for g in 0..total as u32 {
            if (g < self.nb() && self.is_dead(g))
                || !self.is_dir(g)
                || !only.contains(&self.volume(g))
            {
                continue;
            }
            let path = self.dir_path(g, &mut memo_path, 0);
            let c = Cls {
                excluded: exc.iter().any(|e| under(&path, e))
                    || self.dir_skipped(g, &skip, &root_skip, &mut memo_skip, 0),
                included: inc.iter().any(|i| under(&path, i)),
                ancestor: inc.iter().any(|i| {
                    i.len() > path.len() && i.starts_with(&path) && i[path.len()] == b'\\'
                }) || self.parent_of(g).is_none(),
            };
            let key = scope_key(self.volume(g), self.file_id(g));
            if c.excluded {
                delta.excluded.push(key);
            } else if c.included {
                delta.included.push(key);
            } else if c.ancestor {
                delta.ancestors.push(key);
            }
            cls.insert(g, c);
        }

        let mut b = Builder::with_capacity(self.len(), 24);
        for g in 0..total as u32 {
            if g < self.nb() && self.is_dead(g) {
                continue;
            }
            let v = self.volume(g);
            if only.contains(&v) {
                if include_mode && !include_vols.contains(&v.to_ascii_uppercase()) {
                    continue;
                }
                let keep = if self.is_dir(g) {
                    let c = cls[&g];
                    !c.excluded && (!include_mode || c.included || c.ancestor)
                } else {
                    match self.parent_of(g).and_then(|p| cls.get(&p)) {
                        Some(c) => !c.excluded && (!include_mode || c.included),
                        None => !include_mode,
                    }
                };
                if !keep {
                    continue;
                }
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
        (b, delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(volume: u8, id: u64, parent: u64, name: &str, dir: bool) -> OwnedRecord {
        OwnedRecord {
            volume,
            file_id: id,
            parent_id: parent,
            name: name.into(),
            size: 1,
            mtime: 0,
            ctime: 0,
            attrs: if dir { ATTR_DIR } else { 0 },
        }
    }

    /// C:\ (Users\me\{Docs,Videos,Temp}, Windows, Program Files, proj\node_modules) and D:\ (Photos, Backup)
    fn index() -> Index {
        let mut b = Builder::default();
        let recs = vec![
            r(b'C', 5, 5, ".", true),
            r(b'C', 10, 5, "Users", true),
            r(b'C', 11, 10, "me", true),
            r(b'C', 12, 11, "Docs", true),
            r(b'C', 13, 11, "Videos", true),
            r(b'C', 14, 11, "Temp", true),
            r(b'C', 15, 5, "Windows", true),
            r(b'C', 16, 5, "proj", true),
            r(b'C', 17, 16, "node_modules", true),
            r(b'C', 20, 12, "cv.docx", false),
            r(b'C', 21, 13, "holiday.mp4", false),
            r(b'C', 22, 14, "scratch.tmp", false),
            r(b'C', 23, 15, "notepad.exe", false),
            r(b'C', 24, 17, "react.js", false),
            r(b'C', 25, 16, "main.rs", false),
            r(b'C', 26, 11, "top.txt", false),
            r(b'D', 5, 5, ".", true),
            r(b'D', 10, 5, "Photos", true),
            r(b'D', 11, 5, "Backup", true),
            r(b'D', 20, 10, "beach.jpg", false),
            r(b'D', 21, 11, "old.zip", false),
        ];
        for x in &recs {
            b.push(&x.as_ref());
        }
        Index::new(b.finish())
    }

    fn names(i: &Index) -> Vec<String> {
        let g = i.load();
        let mut v: Vec<String> = g
            .search_first(&Query::parse(""), 1000)
            .iter()
            .map(|&x| g.path(x))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn exclude_paths_and_names() {
        let i = index();
        let rules = ScopeRules {
            exclude: vec!["C:\\Users\\me\\Temp".into(), "d:/backup/".into()],
            skip_names: vec!["node_modules".into()],
            skip_root_names: vec!["windows".into()],
            ..Default::default()
        };
        let delta = i.rebase_builder(Builder::default(), &[], Some(&rules)); // no-op rebase keeps volumes, applies nothing
        assert!(delta.volumes.is_empty());
        i.scope_in_place(&rules, &[b'C', b'D']);
        let n = names(&i);
        assert!(n.contains(&"C:\\Users\\me\\Docs\\cv.docx".to_string()));
        assert!(n.contains(&"D:\\Photos\\beach.jpg".to_string()));
        for gone in [
            "scratch.tmp",
            "notepad.exe",
            "react.js",
            "old.zip",
            "node_modules",
            "Temp",
            "Windows",
            "Backup",
        ] {
            assert!(
                !n.iter().any(|p| p.ends_with(gone)),
                "{gone} should be excluded: {n:?}"
            );
        }
        assert!(
            n.iter().any(|p| p.ends_with("main.rs")),
            "sibling of an excluded folder stays"
        );
    }

    #[test]
    fn include_only_keeps_ancestors_and_drops_other_volumes() {
        let i = index();
        let rules = ScopeRules {
            include: vec!["C:\\Users\\me\\Docs".into()],
            ..Default::default()
        };
        i.scope_in_place(&rules, &[b'C', b'D']);
        let n = names(&i);
        assert!(n.contains(&"C:\\Users\\me\\Docs\\cv.docx".to_string()));
        assert!(n.contains(&"C:\\Users\\me\\Docs".to_string()));
        assert!(
            n.contains(&"C:\\Users".to_string()),
            "ancestors stay so paths resolve"
        );
        assert!(
            !n.iter().any(|p| p.starts_with("D:")),
            "a drive with no include root contributes nothing"
        );
        assert!(!n.iter().any(|p| p.ends_with("holiday.mp4")
            || p.ends_with("top.txt")
            || p.ends_with("main.rs")));
    }

    #[test]
    fn live_changes_respect_the_scope() {
        let i = index();
        let rules = ScopeRules {
            exclude: vec!["C:\\Users\\me\\Temp".into()],
            skip_names: vec!["node_modules".into()],
            ..Default::default()
        };
        let mut state = ScopeState::new(&rules);
        let delta = i.scope_in_place(&rules, &[b'C', b'D']);
        state.absorb(delta);
        let batch = vec![
            ((b'C', 40), vec![r(b'C', 40, 14, "new_in_temp.tmp", false)]), // under an excluded dir
            ((b'C', 41), vec![r(b'C', 41, 12, "new_doc.txt", false)]),     // fine
            ((b'C', 42), vec![r(b'C', 42, 11, "node_modules", true)]),     // new skipped-name dir
            ((b'C', 43), vec![r(b'C', 43, 42, "pkg.js", false)]), // inside it, listed before? same batch
            ((b'C', 44), vec![r(b'C', 44, 14, "sub", true)]),     // new dir under excluded
            ((b'C', 45), vec![r(b'C', 45, 44, "deep.tmp", false)]), // inside the new excluded dir
            ((b'C', 22), vec![]),                                 // deletions always pass
        ];
        let kept: Vec<u64> = state
            .filter_changes(batch)
            .into_iter()
            .filter(|(_, r)| !r.is_empty())
            .map(|((_, id), _)| id)
            .collect();
        assert_eq!(kept, vec![41]);
        // child arriving in a later batch than its excluded parent is still dropped
        let later = state.filter_changes(vec![(
            (b'C', 50),
            vec![r(b'C', 50, 44, "later.tmp", false)],
        )]);
        assert!(later[0].1.is_empty());
    }

    #[test]
    fn fingerprint_ignores_order_and_style_but_not_content() {
        let a = ScopeRules {
            exclude: vec!["C:\\A".into(), "C:\\B".into()],
            ..Default::default()
        };
        let b = ScopeRules {
            exclude: vec!["c:/b/".into(), "c:\\a".into()],
            ..Default::default()
        };
        let c = ScopeRules {
            exclude: vec!["C:\\A".into()],
            ..Default::default()
        };
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_ne!(a.fingerprint(), c.fingerprint());
        assert!(ScopeRules::default().is_default());
    }

    #[test]
    fn scope_state_round_trips() {
        let i = index();
        let rules = ScopeRules {
            exclude: vec!["C:\\Users\\me\\Temp".into()],
            ..Default::default()
        };
        let mut st = ScopeState::new(&rules);
        st.absorb(i.scope_in_place(&rules, &[b'C']));
        let mut bytes = Vec::new();
        st.write_to(&mut bytes).unwrap();
        let back = ScopeState::read_from(&rules, &mut bytes.as_slice()).unwrap();
        assert_eq!(back.excluded, st.excluded);
        assert!(back.excluded.contains(&scope_key(b'C', 14)));
        assert!(ScopeState::read_from(&rules, &mut &bytes[..5]).is_err());
    }

    #[test]
    fn why_skipped_explains_each_rule() {
        let r = ScopeRules {
            include: vec![],
            exclude: vec!["D:\\Archive".into()],
            skip_names: vec!["node_modules".into()],
            skip_root_names: vec!["Windows".into()],
        };
        assert!(r
            .why_skipped("D:\\Archive\\old\\a.txt", false)
            .unwrap()
            .contains("excluded"));
        assert!(r.why_skipped("d:\\archive", true).is_some());
        assert!(r
            .why_skipped("C:\\p\\node_modules\\x\\y.js", false)
            .unwrap()
            .contains("node_modules"));
        assert!(
            r.why_skipped("C:\\p\\node_modules", true).is_some(),
            "the folder itself"
        );
        assert!(
            r.why_skipped("C:\\p\\node_modules", false).is_none(),
            "a file with that name is not skipped"
        );
        assert!(r
            .why_skipped("C:\\Windows\\notepad.exe", false)
            .unwrap()
            .contains("top of a drive"));
        assert!(
            r.why_skipped("C:\\Users\\Windows\\a.txt", false).is_none(),
            "only directly under the root"
        );
        assert!(r.why_skipped("C:\\Users\\me\\a.txt", false).is_none());
        let only = ScopeRules {
            include: vec!["D:\\Work".into()],
            ..Default::default()
        };
        assert!(only.why_skipped("D:\\Work\\a.txt", false).is_none());
        assert!(only
            .why_skipped("D:\\Other\\a.txt", false)
            .unwrap()
            .contains("not inside"));
        assert!(
            only.why_skipped("D:\\", true).is_none(),
            "a folder on the way to an included folder is kept"
        );
    }
}
