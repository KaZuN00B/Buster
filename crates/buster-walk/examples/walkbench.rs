//! Walk speed on a real directory tree: walkbench <path> [threads]
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::time::Instant;

fn main() {
    let mut a = std::env::args().skip(1);
    let path = std::path::PathBuf::from(a.next().expect("path"));
    let threads: usize = a.next().and_then(|t| t.parse().ok()).unwrap_or(8);
    let t = Instant::now();
    let (tree, recs) = buster_walk::scan_path(
        b'T',
        path,
        threads,
        &AtomicBool::new(false),
        &AtomicU64::new(0),
    )
    .expect("scan");
    let s = t.elapsed().as_secs_f64();
    println!(
        "{} threads: {} records in {:.2} s = {:.0} records/s ({} entries in tree)",
        threads,
        recs.len(),
        s,
        recs.len() as f64 / s,
        tree.file_count()
    );
}
