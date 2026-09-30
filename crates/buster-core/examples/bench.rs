//! Synthetic benchmark for ADR 0.3 / 0.2. Usage: cargo run --release -p buster-core --example bench -- 1000000 [5000000 ...]
use buster_core::{Builder, FileRecord, Snapshot, ATTR_DIR};
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const WORDS: [&str; 48] = [
    "report",
    "invoice",
    "photo",
    "budget",
    "meeting",
    "notes",
    "draft",
    "final",
    "summary",
    "backup",
    "project",
    "design",
    "image",
    "screenshot",
    "archive",
    "config",
    "readme",
    "index",
    "main",
    "test",
    "data",
    "export",
    "import",
    "template",
    "resume",
    "contract",
    "receipt",
    "travel",
    "family",
    "music",
    "video",
    "document",
    "source",
    "module",
    "release",
    "build",
    "cache",
    "temp",
    "log",
    "update",
    "setup",
    "driver",
    "manual",
    "sample",
    "chart",
    "slides",
    "paper",
    "thesis",
];
const EXTS: [&str; 16] = [
    "pdf", "txt", "docx", "xlsx", "jpg", "png", "rs", "js", "json", "md", "zip", "dll", "exe",
    "log", "mp3", "cs",
];

fn working_set_mb() -> (f64, f64) {
    #[repr(C)]
    struct Pmc {
        cb: u32,
        faults: u32,
        peak_ws: usize,
        ws: usize,
        _rest: [usize; 6],
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn K32GetProcessMemoryInfo(h: isize, p: *mut Pmc, cb: u32) -> i32;
        fn GetCurrentProcess() -> isize;
    }
    let mut p = Pmc {
        cb: std::mem::size_of::<Pmc>() as u32,
        faults: 0,
        peak_ws: 0,
        ws: 0,
        _rest: [0; 6],
    };
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut p, p.cb) };
    (p.ws as f64 / 1e6, p.peak_ws as f64 / 1e6)
}

fn build(n: usize) -> Snapshot {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let mut b = Builder::with_capacity(n, 24);
    let mut dirs: Vec<u64> = vec![5];
    b.push(&FileRecord {
        volume: 0,
        file_id: 5,
        parent_id: 5,
        name: ".",
        size: 0,
        mtime: 0,
        ctime: 0,
        attrs: ATTR_DIR,
    });
    let mut name = String::new();
    for i in 1..n {
        let id = 100 + i as u64;
        let is_dir = rng.below(100) < 12;
        name.clear();
        if is_dir {
            name.push_str(WORDS[rng.below(48)]);
            name.push_str(&rng.below(1000).to_string());
        } else if i % 50_000 == 7 {
            name.push_str("xylophone_score.pdf"); // planted rare match: n/50k hits
        } else {
            name.push_str(WORDS[rng.below(48)]);
            name.push('_');
            name.push_str(WORDS[rng.below(48)]);
            if rng.below(2) == 0 {
                name.push('_');
                name.push_str(&rng.below(10000).to_string());
            }
            name.push('.');
            name.push_str(EXTS[rng.below(16)]);
        }
        let parent = dirs[rng.below(dirs.len())];
        b.push(&FileRecord {
            volume: 0,
            file_id: id,
            parent_id: parent,
            name: &name,
            size: rng.next() % (1 << 24),
            mtime: rng.next() % (1 << 40),
            ctime: rng.next() % (1 << 40),
            attrs: if is_dir { ATTR_DIR } else { 0 },
        });
        if is_dir {
            dirs.push(id);
        }
    }
    b.finish()
}

fn pct(v: &mut Vec<f64>, p: f64) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn time<T>(runs: usize, mut f: impl FnMut() -> T) -> (f64, f64, T) {
    let mut last = f();
    let mut v = Vec::new();
    for _ in 0..runs {
        let t = Instant::now();
        last = f();
        v.push(t.elapsed().as_secs_f64() * 1e3);
    }
    (pct(&mut v, 0.5), pct(&mut v, 0.95), last)
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().unwrap())
        .collect();
    println!(
        "threads={} cpu={}",
        rayon::current_num_threads(),
        std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
    );
    for n in sizes {
        let t = Instant::now();
        let s = build(n);
        let build_s = t.elapsed().as_secs_f64();
        let (ws, peak) = working_set_mb();
        println!("\n== N={n}  build={build_s:.2}s  heap={:.1}MB ({:.1} B/rec)  workingset={ws:.0}MB peak={peak:.0}MB", s.heap_bytes() as f64 / 1e6, s.heap_bytes() as f64 / n as f64);
        println!(
            "{:<26} {:>9} {:>9} {:>9} {:>9} {:>10}",
            "query", "first p50", "first p95", "count p50", "count p95", "matches"
        );
        for q in ["qzxv", "xylophone", "report", "e", ".pdf", "report_final_"] {
            let (f50, f95, page) = time(50, || s.substring_first(q, 100));
            let (c50, c95, cnt) = time(10, || s.substring_count(q));
            println!(
                "{:<26} {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>10}  (page={})",
                format!("substr \"{q}\""),
                f50,
                f95,
                c50,
                c95,
                cnt,
                page.len()
            );
        }
        for q in ["report_", "rep", "xylo"] {
            let (p50, p95, r) = time(200, || s.prefix(q).len());
            println!(
                "{:<26} {:>8.3}ms {:>8.3}ms {:>9} {:>9} {:>10}",
                format!("prefix \"{q}\""),
                p50,
                p95,
                "-",
                "-",
                r
            );
        }
        let t = Instant::now();
        let mut total = 0;
        for i in (0..n as u32).step_by(n / 100) {
            total += s.path(i).len();
        }
        println!(
            "100 path() reconstructions: {:.3}ms total, avg len {}",
            t.elapsed().as_secs_f64() * 1e3,
            total / 100
        );
    }
}
