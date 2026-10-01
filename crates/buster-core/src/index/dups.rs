//! Duplicate detection from the index alone: no file is read. Files are grouped by (case-insensitive) name,
//! optionally plus size. Hard links to the same file are not duplicates. Directories can be skipped by name.

use super::*;
use rayon::prelude::*;

#[derive(Debug, Clone)]
pub struct DupOpts {
    /// Group by name and size (almost certainly identical) instead of by name alone (versions of a file).
    pub by_size: bool,
    /// Ignore files smaller than this (zero-byte files are always ignored).
    pub min_size: u64,
    /// Skip every directory with one of these names, at any depth.
    pub skip_names: Vec<String>,
    /// Skip directories with these names directly under a drive root (Windows, Program Files, ...).
    pub skip_root_names: Vec<String>,
    pub max_groups: usize,
}

impl Default for DupOpts {
    fn default() -> Self {
        DupOpts {
            by_size: true,
            min_size: 1,
            skip_names: Vec::new(),
            skip_root_names: Vec::new(),
            max_groups: 2000,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DupFile {
    /// Global record id in the generation that produced it.
    pub id: u32,
    pub size: u64,
    /// Windows FILETIME.
    pub mtime: u64,
}

#[derive(Debug, Clone)]
pub struct DupGroup {
    /// File name of the newest copy.
    pub name: String,
    /// Newest first.
    pub files: Vec<DupFile>,
    /// Bytes freed by removing every copy except the newest.
    pub wasted: u64,
}

#[derive(Debug, Clone, Default)]
pub struct DupResult {
    pub groups: Vec<DupGroup>,
    pub total_groups: usize,
    pub total_files: usize,
    pub total_wasted: u64,
}

fn fnv(bytes: &[u8], seed: u64) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

impl Generation {
    /// True if directory `d` or one of its ancestors is skipped. Memoized; depth-limited against corrupt trees.
    pub(super) fn dir_skipped(
        &self,
        d: u32,
        skip: &[Vec<u8>],
        root_skip: &[Vec<u8>],
        memo: &mut HashMap<u32, bool>,
        depth: u32,
    ) -> bool {
        if let Some(&v) = memo.get(&d) {
            return v;
        }
        let v = match self.parent_of(d) {
            None => false, // a drive root
            Some(_) if depth > 512 => false,
            Some(p) => {
                let name = self.folded_name(d);
                skip.iter().any(|s| s == name)
                    || (self.parent_of(p).is_none() && root_skip.iter().any(|s| s == name))
                    || self.dir_skipped(p, skip, root_skip, memo, depth + 1)
            }
        };
        memo.insert(d, v);
        v
    }

    pub fn duplicates(&self, o: &DupOpts) -> DupResult {
        let fold_all = |v: &[String]| v.iter().map(|s| fold(s)).collect::<Vec<_>>();
        let (skip, root_skip) = (fold_all(&o.skip_names), fold_all(&o.skip_root_names));
        let nb = self.nb();
        let mut memo = HashMap::new();
        let mut keys: Vec<(u64, u32)> = Vec::new();
        for g in 0..(nb as usize + self.overlay.len()) as u32 {
            if (g < nb && self.is_dead(g)) || self.is_dir(g) {
                continue;
            }
            let size = self.size(g);
            if size == 0 || size < o.min_size {
                continue;
            }
            if let Some(p) = self.parent_of(g) {
                if self.dir_skipped(p, &skip, &root_skip, &mut memo, 0) {
                    continue;
                }
            }
            keys.push((
                fnv(self.folded_name(g), if o.by_size { size } else { 0 }),
                g,
            ));
        }
        keys.par_sort_unstable();

        let mut groups: Vec<DupGroup> = Vec::new();
        let mut i = 0;
        while i < keys.len() {
            let mut j = i + 1;
            while j < keys.len() && keys[j].0 == keys[i].0 {
                j += 1;
            }
            if j - i >= 2 {
                // a hash run can mix different names (collision): split by the exact key
                let mut exact: HashMap<(&[u8], u64), Vec<u32>> = HashMap::new();
                for &(_, g) in &keys[i..j] {
                    exact
                        .entry((
                            self.folded_name(g),
                            if o.by_size { self.size(g) } else { 0 },
                        ))
                        .or_default()
                        .push(g);
                }
                for (_, ids) in exact {
                    if ids.len() >= 2 {
                        if let Some(grp) = self.make_group(&ids, o.by_size) {
                            groups.push(grp);
                        }
                    }
                }
            }
            i = j;
        }
        groups.sort_by(|a, b| b.wasted.cmp(&a.wasted).then_with(|| a.name.cmp(&b.name)));
        let mut r = DupResult {
            total_groups: groups.len(),
            total_files: groups.iter().map(|g| g.files.len()).sum(),
            total_wasted: groups.iter().map(|g| g.wasted).sum(),
            groups,
        };
        r.groups.truncate(o.max_groups);
        r
    }

    fn make_group(&self, ids: &[u32], by_size: bool) -> Option<DupGroup> {
        // hard links share (volume, file id): keep one name per physical file
        let mut seen = std::collections::HashSet::new();
        let mut files: Vec<DupFile> = ids
            .iter()
            .filter(|&&g| seen.insert((self.volume(g), self.file_id(g))))
            .map(|&g| DupFile {
                id: g,
                size: self.size(g),
                mtime: self.mtime(g),
            })
            .collect();
        if files.len() < 2 {
            return None;
        }
        files.sort_by(|a, b| {
            b.mtime
                .cmp(&a.mtime)
                .then(b.size.cmp(&a.size))
                .then(a.id.cmp(&b.id))
        });
        let wasted = if by_size {
            files[0].size * (files.len() as u64 - 1)
        } else {
            files[1..].iter().map(|f| f.size).sum()
        };
        Some(DupGroup {
            name: self.name(files[0].id).to_string(),
            files,
            wasted,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: u64, parent: u64, name: &str, size: u64, mtime: u64, attrs: u32) -> OwnedRecord {
        OwnedRecord {
            volume: b'C',
            file_id: id,
            parent_id: parent,
            name: name.into(),
            size,
            mtime,
            ctime: 0,
            attrs,
        }
    }

    fn index() -> Index {
        let mut b = Builder::default();
        let recs = vec![
            r(5, 5, ".", 0, 0, ATTR_DIR),
            r(10, 5, "Users", 0, 0, ATTR_DIR),
            r(11, 10, "me", 0, 0, ATTR_DIR),
            r(12, 11, "Docs", 0, 0, ATTR_DIR),
            r(13, 11, "Backup", 0, 0, ATTR_DIR),
            r(14, 11, "node_modules", 0, 0, ATTR_DIR),
            r(15, 5, "Windows", 0, 0, ATTR_DIR),
            // same name + size in three places, different mtimes: newest is id 22
            r(20, 12, "Report.pdf", 100, 1000, 0),
            r(21, 13, "report.PDF", 100, 500, 0),
            r(22, 11, "report.pdf", 100, 2000, 0),
            // same name, different size (a newer version)
            r(23, 12, "notes.txt", 10, 100, 0),
            r(24, 13, "notes.txt", 20, 300, 0),
            // in skipped folders
            r(25, 14, "report.pdf", 100, 9999, 0),
            r(26, 15, "report.pdf", 100, 9999, 0),
            // unique, zero-byte duplicates
            r(27, 12, "unique.bin", 5, 1, 0),
            r(28, 12, "empty.txt", 0, 1, 0),
            r(29, 13, "empty.txt", 0, 1, 0),
        ];
        for x in &recs {
            b.push(&x.as_ref());
        }
        // a hard link: same file id 20 also named in Backup
        b.push(&r(20, 13, "Report.pdf", 100, 1000, 0).as_ref());
        Index::new(b.finish())
    }

    #[test]
    fn groups_newest_first_and_ignores_hard_links_and_empty_files() {
        let g = index().load();
        let res = g.duplicates(&DupOpts {
            skip_names: vec!["node_modules".into()],
            skip_root_names: vec!["windows".into()],
            ..Default::default()
        });
        assert_eq!(
            res.total_groups, 1,
            "only the three report.pdf copies match by name+size"
        );
        let grp = &res.groups[0];
        assert_eq!(grp.files.len(), 3);
        assert_eq!(g.file_id(grp.files[0].id), 22, "newest first");
        assert_eq!(
            grp.files.iter().map(|f| f.mtime).collect::<Vec<_>>(),
            vec![2000, 1000, 500]
        );
        assert_eq!(grp.wasted, 200);
        assert_eq!(res.total_wasted, 200);
    }

    #[test]
    fn skip_lists_change_the_result_and_name_mode_finds_versions() {
        let g = index().load();
        let all = g.duplicates(&DupOpts::default());
        assert_eq!(
            all.groups[0].files.len(),
            5,
            "without skips the node_modules and Windows copies count"
        );
        let by_name = g.duplicates(&DupOpts {
            by_size: false,
            skip_names: vec!["node_modules".into()],
            skip_root_names: vec!["windows".into()],
            ..Default::default()
        });
        assert_eq!(by_name.total_groups, 2, "report.pdf and notes.txt");
        let notes = by_name
            .groups
            .iter()
            .find(|x| x.name == "notes.txt")
            .unwrap();
        assert_eq!(g.size(notes.files[0].id), 20, "newest version first");
        assert_eq!(notes.wasted, 10);
        let min = g.duplicates(&DupOpts {
            min_size: 50,
            skip_names: vec!["node_modules".into()],
            ..Default::default()
        });
        assert!(min.groups.iter().all(|x| x.files[0].size >= 50));
    }

    #[test]
    fn overlay_changes_are_respected() {
        let idx = index();
        idx.apply(vec![
            ((b'C', 22), vec![]),
            ((b'C', 30), vec![r(30, 12, "report.pdf", 100, 3000, 0)]),
        ]);
        let g = idx.load();
        let res = g.duplicates(&DupOpts {
            skip_names: vec!["node_modules".into()],
            skip_root_names: vec!["windows".into()],
            ..Default::default()
        });
        assert_eq!(res.groups[0].files.len(), 3);
        assert_eq!(
            g.file_id(res.groups[0].files[0].id),
            30,
            "new file is newest"
        );
    }
}
