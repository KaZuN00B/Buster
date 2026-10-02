//! "Search inside files": read the candidate files from the disk and keep those that contain every search text.
//!
//! No content index exists. The name, folder, type, size and date parts of the query first narrow the index to a list of
//! candidate files; this module then reads them on a few background threads, so results appear while the search runs and
//! nothing is stored or kept up to date. Candidates are text and code files up to `MAX_BYTES`, unless the query names a
//! type itself (`ext:`, `kind:`), and a file that looks binary is skipped.

use buster_core::{kind, Generation};
use rayon::prelude::*;
use std::borrow::Cow;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Largest file that is read by default (a bigger file is skipped).
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// What a search inside files reads; the defaults are the safe ones.
#[derive(Debug, Clone, PartialEq)]
pub struct ContentOptions {
    /// Largest file that is read, in bytes.
    pub max_bytes: u64,
    /// Extensions (lower case, no dot) read as text in addition to the built-in ones.
    pub extra_exts: Vec<String>,
    /// Also read inside caches, package folders and system folders.
    pub noise: bool,
}

impl Default for ContentOptions {
    fn default() -> Self {
        ContentOptions {
            max_bytes: MAX_BYTES,
            extra_exts: Vec::new(),
            noise: false,
        }
    }
}
/// How many files are read at the same time.
const THREADS: usize = 4;

/// Extensions of text files that `kind` does not call text.
const EXTRA_TEXT: [&str; 14] = [
    "csv",
    "tsv",
    "svg",
    "env",
    "gitignore",
    "lock",
    "srt",
    "vtt",
    "tex",
    "bib",
    "rst",
    "adoc",
    "properties",
    "gradle",
];

/// Where a running search is.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub searched: usize,
    pub total: usize,
    pub matches: usize,
    pub finished: bool,
}

/// Where the first search text was found in a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// Line number, counting from 1.
    pub line: u32,
    /// How many times the first text occurs in the file.
    pub count: u32,
    /// That line, trimmed and shortened.
    pub text: String,
}

pub struct ContentJob {
    total: usize,
    searched: AtomicUsize,
    /// Global id and the line where the first text was found.
    matches: Mutex<Vec<(u32, Hit)>>,
    finished: AtomicBool,
    cancelled: AtomicBool,
}

/// A search text, lower-cased once. `ascii` texts are looked for in an ASCII-lower-cased copy of the bytes.
struct Term {
    bytes: Vec<u8>,
    ascii: bool,
}

impl ContentJob {
    /// Start reading `candidates` (global ids of `gen`) for files that contain all of `texts`.
    pub fn start(
        gen: Arc<Generation>,
        candidates: Vec<u32>,
        texts: &[String],
        max_bytes: u64,
    ) -> Arc<ContentJob> {
        let job = Arc::new(ContentJob {
            total: candidates.len(),
            searched: AtomicUsize::new(0),
            matches: Mutex::new(Vec::new()),
            finished: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });
        let terms: Vec<Term> = texts
            .iter()
            .map(|t| {
                let lower = t.to_lowercase();
                Term {
                    ascii: lower.is_ascii(),
                    bytes: lower.into_bytes(),
                }
            })
            .collect();
        let me = job.clone();
        std::thread::spawn(move || {
            if let Ok(pool) = rayon::ThreadPoolBuilder::new().num_threads(THREADS).build() {
                pool.install(|| {
                    candidates.par_chunks(64).for_each(|chunk| {
                        for &g in chunk {
                            if me.cancelled.load(Ordering::Relaxed) {
                                return;
                            }
                            if let Some(hit) = file_has_all(&gen.path(g), &terms, max_bytes) {
                                me.matches.lock().unwrap().push((g, hit));
                            }
                            me.searched.fetch_add(1, Ordering::Relaxed);
                        }
                    });
                });
            }
            me.finished.store(true, Ordering::Release);
        });
        job
    }

    /// Stop reading; matches found so far stay.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn progress(&self) -> Progress {
        // finished first: when it is set, every match is already in the list
        let finished = self.finished.load(Ordering::Acquire);
        Progress {
            searched: self.searched.load(Ordering::Relaxed).min(self.total),
            total: self.total,
            matches: self.matches.lock().unwrap().len(),
            finished,
        }
    }

    /// The matches from position `from` on, in the order they were found, and whether the search had finished before
    /// they were read (so there is nothing more to come).
    pub fn matches_from(&self, from: usize) -> (Vec<(u32, Hit)>, bool) {
        let finished = self.finished.load(Ordering::Acquire);
        let m = self.matches.lock().unwrap();
        (m.get(from..).unwrap_or(&[]).to_vec(), finished)
    }
}

/// File attributes of files whose content is not on this PC (cloud placeholders): reading one would download it.
pub const NOT_LOCAL: u32 = 0x1000 | 0x40000 | 0x400000;

/// Files the index lists that are worth reading: not folders, not empty, not too big, not cloud-only, and text unless the
/// query chose a type.
pub fn candidates(
    gen: &Generation,
    ids: Vec<u32>,
    any_type: bool,
    opts: &ContentOptions,
) -> Vec<u32> {
    ids.into_iter()
        .filter(|&g| {
            let size = gen.size(g);
            !gen.is_dir(g)
                && size > 0
                && size <= opts.max_bytes
                && gen.attrs(g) & NOT_LOCAL == 0
                && (any_type || is_text(gen.kind(g), &gen.name(g), &opts.extra_exts))
        })
        .collect()
}

/// How much of a file the preview shows.
pub const PREVIEW_BYTES: usize = 64 * 1024;

/// The start of a text file for the preview pane: at most `max` bytes, `truncated` when the file goes on. `None` for a
/// file that cannot be read or does not look like text. UTF-8 (with or without a BOM) and UTF-16 with a BOM are understood.
pub fn read_preview(path: &str, max: usize) -> Option<(String, bool)> {
    let f = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    f.take(max as u64 + 1).read_to_end(&mut data).ok()?;
    let truncated = data.len() > max;
    data.truncate(max);
    let text = match &data[..] {
        [0xFF, 0xFE, rest @ ..] | [0xFE, 0xFF, rest @ ..] => {
            let le = data[0] == 0xFF;
            let units: Vec<u16> = rest
                .chunks_exact(2)
                .map(|c| {
                    if le {
                        u16::from_le_bytes([c[0], c[1]])
                    } else {
                        u16::from_be_bytes([c[0], c[1]])
                    }
                })
                .collect();
            String::from_utf16_lossy(&units)
        }
        _ => {
            let d = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&data);
            if d[..d.len().min(4096)].contains(&0) {
                return None; // binary
            }
            match std::str::from_utf8(d) {
                Ok(s) => s.to_string(),
                // a cut in the middle of a character at the end is not an error; anything else is not UTF-8 text
                Err(e) if truncated && d.len() - e.valid_up_to() < 4 => {
                    String::from_utf8_lossy(&d[..e.valid_up_to()]).into_owned()
                }
                Err(_) => String::from_utf8_lossy(d).into_owned(),
            }
        }
    };
    Some((text, truncated))
}

fn is_text(k: u8, name: &str, extra: &[String]) -> bool {
    k == kind::TEXT
        || name.rsplit_once('.').is_some_and(|(_, e)| {
            EXTRA_TEXT.iter().any(|x| e.eq_ignore_ascii_case(x))
                || extra.iter().any(|x| e.eq_ignore_ascii_case(x))
        })
}

/// The line holding the first term, if the file at `path` contains every term. Unreadable and binary files do not.
fn file_has_all(path: &str, terms: &[Term], max_bytes: u64) -> Option<Hit> {
    let f = std::fs::File::open(path).ok()?;
    let mut data = Vec::new();
    f.take(max_bytes).read_to_end(&mut data).ok()?;
    find_all(&data, terms)
}

fn find_all(data: &[u8], terms: &[Term]) -> Option<Hit> {
    // `orig` is the text as written, `text` its lower-case copy; both have the same lines
    let (orig, text): (Cow<[u8]>, Vec<u8>) = match data {
        [0xFF, 0xFE, rest @ ..] => decode16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => decode16(rest, u16::from_be_bytes),
        _ => {
            let data = data.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(data);
            if data[..data.len().min(4096)].contains(&0) {
                return None; // binary
            }
            if terms.iter().all(|t| t.ascii) {
                (Cow::Borrowed(data), data.to_ascii_lowercase())
            } else {
                let s = String::from_utf8_lossy(data);
                let lower = s.to_lowercase().into_bytes();
                (Cow::Owned(s.into_owned().into_bytes()), lower)
            }
        }
    };
    let mut first = 0;
    for (i, t) in terms.iter().enumerate() {
        let at = memchr::memmem::find(&text, &t.bytes)?;
        if i == 0 {
            first = at;
        }
    }
    let line_no = memchr::memchr_iter(10, &text[..first]).count(); // 10 = line feed
    let line = orig.split(|&b| b == 10).nth(line_no).unwrap_or_default();
    Some(Hit {
        line: line_no as u32 + 1,
        count: memchr::memmem::find_iter(&text, &terms[0].bytes).count() as u32,
        text: snippet(&String::from_utf8_lossy(line), &terms[0]),
    })
}

const SNIPPET_CHARS: usize = 200;

/// A line shortened to a window around the term, with surrounding space removed.
fn snippet(line: &str, term: &Term) -> String {
    let line = line.trim();
    if line.chars().count() <= SNIPPET_CHARS {
        return line.to_string();
    }
    let lower = line.to_lowercase();
    let before = lower
        .find(&*String::from_utf8_lossy(&term.bytes))
        .map_or(0, |b| lower[..b].chars().count());
    let start = before.saturating_sub(SNIPPET_CHARS / 4);
    let cut: String = line.chars().skip(start).take(SNIPPET_CHARS).collect();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        cut.trim(),
        if start + SNIPPET_CHARS < line.chars().count() {
            "…"
        } else {
            ""
        }
    )
}

/// UTF-16 text, as written and as lower-case UTF-8.
fn decode16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> (Cow<'static, [u8]>, Vec<u8>) {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
    let s = String::from_utf16_lossy(&units);
    let lower = s.to_lowercase().into_bytes();
    (Cow::Owned(s.into_bytes()), lower)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contains_all(data: &[u8], terms: &[Term]) -> bool {
        find_all(data, terms).is_some()
    }

    fn terms(t: &[&str]) -> Vec<Term> {
        t.iter()
            .map(|s| {
                let l = s.to_lowercase();
                Term {
                    ascii: l.is_ascii(),
                    bytes: l.into_bytes(),
                }
            })
            .collect()
    }

    #[test]
    fn matches_text_ignoring_case_and_needs_every_term() {
        let t = b"The Quick brown fox\r\njumps over the lazy dog";
        assert!(contains_all(t, &terms(&["quick"])));
        assert!(contains_all(t, &terms(&["QUICK brown", "lazy"])));
        assert!(
            contains_all(t, &terms(&["fox\r\njumps"])),
            "a phrase may span a line break"
        );
        assert!(!contains_all(t, &terms(&["quick", "cat"])));
        assert!(
            !contains_all(t, &terms(&["quick  brown"])),
            "spaces are literal"
        );
    }

    #[test]
    fn non_ascii_text_utf16_and_bom() {
        assert!(contains_all("Crème Brûlée".as_bytes(), &terms(&["brûlée"])));
        assert!(
            contains_all("CRÈME".as_bytes(), &terms(&["crème"])),
            "Unicode case folding"
        );
        let mut u16le = vec![0xFF, 0xFE];
        for u in "Hello World é".encode_utf16() {
            u16le.extend(u.to_le_bytes());
        }
        assert!(
            contains_all(&u16le, &terms(&["world é"])),
            "UTF-16 with a BOM is read as text"
        );
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend(b"needle");
        assert!(contains_all(&with_bom, &terms(&["needle"])));
    }

    #[test]
    fn the_snippet_is_the_line_with_the_first_text() {
        let t = terms(&["needle", "alpha"]);
        let found = |d: &str| find_all(d.as_bytes(), &t).map(|h| h.text);
        assert_eq!(
            found("alpha first\r\n  The NEEDLE is here \r\nend").as_deref(),
            Some("The NEEDLE is here"),
            "as written, trimmed, without the line break"
        );
        assert_eq!(found("only alpha"), None);
        assert_eq!(
            find_all("Crème\nÉCOLE Brûlée".as_bytes(), &terms(&["école"]))
                .map(|h| h.text)
                .as_deref(),
            Some("ÉCOLE Brûlée")
        );
        let long = format!("{} needle {} alpha", "x".repeat(500), "y".repeat(500));
        let s = found(&long).unwrap();
        assert!(s.contains("needle") && s.starts_with('…') && s.ends_with('…'));
        assert!(s.chars().count() <= SNIPPET_CHARS + 2, "{}", s.len());
        let hit = find_all(
            b"one\ntwo needle\r\nthree\nNeedle again, needle",
            &terms(&["needle", "one"]),
        )
        .unwrap();
        assert_eq!(
            (hit.line, hit.count),
            (2, 3),
            "the line of the first text and how often it occurs: {hit:?}"
        );
        let mut u16le = vec![0xFF, 0xFE];
        for u in "x\nHello World".encode_utf16() {
            u16le.extend(u.to_le_bytes());
        }
        assert_eq!(
            find_all(&u16le, &terms(&["world"]))
                .map(|h| h.text)
                .as_deref(),
            Some("Hello World")
        );
    }

    #[test]
    fn previews_read_the_start_of_text_files_only() {
        let dir = std::env::temp_dir().join(format!("buster-preview-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let w = |n: &str, b: &[u8]| {
            let p = dir.join(n);
            std::fs::write(&p, b).unwrap();
            p.to_string_lossy().into_owned()
        };
        assert_eq!(
            read_preview(&w("a.txt", b"hello\nworld"), 100),
            Some(("hello\nworld".into(), false))
        );
        let long = "é".repeat(100); // two bytes each
        let (t, cut) = read_preview(&w("b.txt", long.as_bytes()), 51).unwrap();
        assert!(
            cut && t == "é".repeat(25),
            "a cut inside a character drops the half character: {t:?}"
        );
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend(b"x");
        assert_eq!(read_preview(&w("c.txt", &bom), 10).unwrap().0, "x");
        let mut u16 = vec![0xFF, 0xFE];
        for u in "hi é".encode_utf16() {
            u16.extend(u.to_le_bytes());
        }
        assert_eq!(read_preview(&w("d.txt", &u16), 100).unwrap().0, "hi é");
        assert_eq!(
            read_preview(&w("e.bin", b"MZ\x90\0\0text"), 100),
            None,
            "binary"
        );
        assert_eq!(
            read_preview(&w("f.txt", b""), 100),
            Some((String::new(), false))
        );
        assert_eq!(
            read_preview(&dir.join("missing.txt").to_string_lossy(), 10),
            None
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn binary_files_are_skipped() {
        let mut b = b"MZ\x90\x00 needle inside an exe".to_vec();
        assert!(!contains_all(&b, &terms(&["needle"])));
        b.clear();
        b.extend(b"plain needle");
        assert!(contains_all(&b, &terms(&["needle"])));
        assert!(!contains_all(b"", &terms(&["x"])));
    }

    #[test]
    fn a_job_reads_real_files_and_can_be_cancelled() {
        use buster_core::{Builder, FileRecord, Index};
        // not under the temp folder: AppData is one of the folders a content search leaves out
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("content-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let files = [
            ("a.txt", "alpha needle here"),
            ("b.txt", "nothing"),
            ("c.rs", "NEEDLE in code"),
        ];
        for (n, c) in files {
            std::fs::write(dir.join(n), c).unwrap();
        }
        std::fs::write(dir.join("d.bin"), b"\0\0needle").unwrap();
        std::fs::create_dir_all(dir.join("node_modules")).unwrap();
        std::fs::write(
            dir.join("node_modules").join("n.txt"),
            "needle in a package",
        )
        .unwrap();
        // index the temp folder the way a scan would: the folder chain, then its files
        let mut b = Builder::default();
        let root = dir.to_string_lossy().to_string();
        let mut parts = root.split('\\');
        let drive = parts.next().unwrap().to_string(); // "C:"
        b.push(&FileRecord {
            volume: drive.as_bytes()[0],
            file_id: 5,
            parent_id: 5,
            name: ".",
            size: 0,
            mtime: 0,
            ctime: 0,
            attrs: 0x10,
        });
        let mut parent = 5u64;
        let mut id = 100u64;
        for p in parts {
            b.push(&FileRecord {
                volume: drive.as_bytes()[0],
                file_id: id,
                parent_id: parent,
                name: p,
                size: 0,
                mtime: 0,
                ctime: 0,
                attrs: 0x10,
            });
            parent = id;
            id += 1;
        }
        let all = ["a.txt", "b.txt", "c.rs", "d.bin"];
        for n in all {
            let size = std::fs::metadata(dir.join(n)).unwrap().len();
            b.push(&FileRecord {
                volume: drive.as_bytes()[0],
                file_id: id,
                parent_id: parent,
                name: n,
                size,
                mtime: 0,
                ctime: 0,
                attrs: 0,
            });
            id += 1;
        }
        // a cloud-only placeholder is never read, whatever its size
        b.push(&FileRecord {
            volume: drive.as_bytes()[0],
            file_id: id + 100,
            parent_id: parent,
            name: "cloud.txt",
            size: 5,
            mtime: 0,
            ctime: 0,
            attrs: 0x40_0000,
        });
        let nm = id;
        b.push(&FileRecord {
            volume: drive.as_bytes()[0],
            file_id: nm,
            parent_id: parent,
            name: "node_modules",
            size: 0,
            mtime: 0,
            ctime: 0,
            attrs: 0x10,
        });
        b.push(&FileRecord {
            volume: drive.as_bytes()[0],
            file_id: nm + 1,
            parent_id: nm,
            name: "n.txt",
            size: 19,
            mtime: 0,
            ctime: 0,
            attrs: 0,
        });
        let idx = Index::new(b.finish());
        let gen = idx.load();
        let ids: Vec<u32> = (0..gen.len() as u32).collect();
        let opts = ContentOptions::default();
        let text_only = candidates(&gen, ids.clone(), false, &opts);
        assert_eq!(
            text_only.len(),
            4,
            "folders and the .bin file are not candidates: {text_only:?}"
        );
        assert!(
            !candidates(&gen, ids.clone(), true, &opts)
                .iter()
                .any(|&g| &*gen.name(g) == "cloud.txt"),
            "files that are not on this PC are not read"
        );
        let job = ContentJob::start(
            gen.clone(),
            candidates(&gen, ids.clone(), true, &opts),
            &["needle".to_string()],
            MAX_BYTES,
        );
        let t = std::time::Instant::now();
        while !job.progress().finished && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (m, done) = job.matches_from(0);
        assert!(done);
        let mut names: Vec<String> = m.iter().map(|(g, _)| gen.name(*g).to_string()).collect();
        assert!(
            m.iter()
                .all(|(_, hit)| hit.text.to_lowercase().contains("needle") && hit.line == 1),
            "{m:?}"
        );
        names.sort();
        assert_eq!(
            names,
            ["a.txt", "c.rs", "n.txt"],
            "the binary file is skipped even when any type is allowed"
        );
        assert_eq!(job.progress().searched, 5);
        let job2 = ContentJob::start(
            gen.clone(),
            (0..gen.len() as u32).collect(),
            &["needle".to_string()],
            MAX_BYTES,
        );
        job2.cancel();
        // the options: a smaller size limit drops files, extra extensions add them
        let small = ContentOptions {
            max_bytes: 16,
            ..ContentOptions::default()
        };
        let by_size: Vec<String> = candidates(&gen, ids.clone(), true, &small)
            .iter()
            .map(|&g| gen.name(g).to_string())
            .collect();
        assert!(
            by_size.iter().all(|n| n != "a.txt"),
            "a.txt is 17 bytes, over the limit of 16: {by_size:?}"
        );
        assert!(
            candidates(&gen, ids.clone(), false, &opts)
                .iter()
                .all(|&g| &*gen.name(g) != "d.bin"),
            "unknown extensions are not text"
        );
        let more = ContentOptions {
            extra_exts: vec!["bin".into()],
            ..ContentOptions::default()
        };
        assert!(
            candidates(&gen, ids.clone(), false, &more)
                .iter()
                .any(|&g| &*gen.name(g) == "d.bin"),
            "an extension the user added counts as text"
        );
        let t = std::time::Instant::now();
        while !job2.progress().finished && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(job2.progress().finished, "a cancelled job still ends");
        // through a session: the rest of the query narrows the files that are read, results arrive while it runs
        // a plain search leaves the package folder out; naming a folder in the query (a path) is a deliberate choice
        let f1 = crate::Filters {
            content: vec!["needle".into()],
            ..Default::default()
        };
        let mut plain =
            crate::Session::new(gen.clone(), "txt", &f1, crate::SortKey::None, false, 10);
        let mut scoped = crate::Session::new(
            gen.clone(),
            "txt buster-engine\\content-test",
            &f1,
            crate::SortKey::None,
            false,
            10,
        );
        let wait = |s: &mut crate::Session| {
            let t = std::time::Instant::now();
            while !s.known().1 && t.elapsed().as_secs() < 10 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        wait(&mut plain);
        wait(&mut scoped);
        assert_eq!(plain.known(), (1, true), "node_modules is left out");
        assert_eq!(
            scoped.known(),
            (2, true),
            "unless the search names a folder"
        );
        let f = crate::Filters {
            content: vec!["NEEDLE".into()],
            ..Default::default()
        };
        let mut s = crate::Session::new(gen.clone(), "", &f, crate::SortKey::None, false, 10);
        let _ = s.rows(0, 10); // reading rows while the search runs must not replace what it finds
        wait(&mut s);
        assert_eq!(
            s.known(),
            (2, true),
            "text files only by default (the .bin file is not a candidate)"
        );
        let mut s = crate::Session::new(gen.clone(), "txt", &f, crate::SortKey::Name, true, 10);
        wait(&mut s);
        let rows: Vec<String> = s.rows(0, 10).into_iter().map(|r| r.name).collect();
        assert_eq!(
            rows,
            ["a.txt"],
            "the name part narrows the candidates, the sort key is ignored"
        );
        let both = crate::Filters {
            content: vec!["needle".into(), "alpha".into()],
            ..Default::default()
        };
        let mut s = crate::Session::new(gen.clone(), "", &both, crate::SortKey::None, false, 10);
        wait(&mut s);
        assert_eq!(s.known(), (1, true), "every text must be in the file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
