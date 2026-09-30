//! Live verification on a real NTFS volume: scan time, oracle check vs std::fs, USN latency.
//! Usage (elevated): cargo run --release -p buster-ntfs --example scan -- C
use buster_core::{Builder, Index, Query};
use buster_ntfs::{is_elevated, NtfsError, Volume, WatchEnd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn wait_for(idx: &Index, q: &str, present: bool) -> Option<f64> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        let hit = idx.load().search_count(&Query::parse(q)) > 0;
        if hit == present {
            return Some(t.elapsed().as_secs_f64() * 1e3);
        }
        std::thread::sleep(Duration::from_micros(200));
    }
    None
}

fn main() {
    let letter = std::env::args().nth(1).unwrap_or("C".into()).as_bytes()[0];
    println!(
        "elevated={}  ntfs volumes={:?}",
        is_elevated(),
        buster_ntfs::ntfs_volumes()
            .iter()
            .map(|&c| c as char)
            .collect::<Vec<_>>()
    );
    let mut vol = match Volume::open(letter) {
        Ok(v) => v,
        Err(NtfsError::NeedsElevation) => {
            println!("NEEDS ELEVATION: {}", NtfsError::NeedsElevation);
            return;
        }
        Err(e) => panic!("{e}"),
    };
    let est = vol.estimated_records();
    let t = Instant::now();
    let mut b = Builder::with_capacity(est as usize, 24);
    let journal = vol.scan(&mut b, &|_, _| {}).expect("scan");
    let scan_s = t.elapsed().as_secs_f64();
    let t2 = Instant::now();
    let snap = b.finish();
    let n = snap.len();
    println!("scan+push={scan_s:.2}s finish(sort,hash)={:.2}s  records={n} (mft est {est})  heap={:.1}MB ({:.1} B/rec)  journal={journal:?}", t2.elapsed().as_secs_f64(), snap.heap_bytes() as f64 / 1e6, snap.heap_bytes() as f64 / n as f64);
    let idx = Arc::new(Index::new(snap));

    // oracle: sampled records must exist on disk with the same size
    let g = idx.load();
    let (mut ok, mut missing, mut size_bad, mut checked) = (0, 0, 0, 0);
    let step = (n / 4000).max(1);
    for i in (0..n as u32).step_by(step) {
        if g.is_dir(i) || g.file_id(i) < 24 {
            continue;
        }
        let p = g.path(i);
        checked += 1;
        match std::fs::symlink_metadata(&p) {
            Ok(m) => {
                if m.len() == g.size(i) {
                    ok += 1
                } else {
                    size_bad += 1;
                    if size_bad <= 12 {
                        println!(
                            "  size mismatch: {p} index={} disk={} attrs={:#x}",
                            g.size(i),
                            m.len(),
                            g.attrs(i)
                        );
                    }
                }
            }
            Err(_) => missing += 1,
        }
    }
    println!(
        "oracle: checked={checked} ok={ok} size_mismatch={size_bad} missing_on_disk={missing}"
    );
    for q in [
        "windows",
        "system32 dll",
        "notepad.exe",
        "windows\\system32\\ .dll",
        "busterdemo\\",
    ] {
        let t = Instant::now();
        let r = g.search_first(&Query::parse(q), 100);
        println!(
            "query {q:?}: {} hits in {:.2}ms  e.g. {}",
            r.len(),
            t.elapsed().as_secs_f64() * 1e3,
            r.first().map(|&i| g.path(i)).unwrap_or_default()
        );
    }

    // USN watcher latency
    let stop = Arc::new(AtomicBool::new(false));
    let (idx2, stop2) = (idx.clone(), stop.clone());
    let w = std::thread::spawn(move || {
        let v = Volume::open(letter).unwrap();
        v.watch(journal, &stop2, |changes, _| idx2.apply(changes))
    });
    std::thread::sleep(Duration::from_millis(500));
    let dir = std::env::temp_dir();
    let stamp = format!(
        "{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    );
    let a = dir.join(format!("busterprobe_{stamp}_a.txt"));
    let c = dir.join(format!("busterprobe_{stamp}_renamed.txt"));
    let key = format!("busterprobe_{stamp}");
    let t = Instant::now();
    std::fs::write(&a, b"hello").unwrap();
    println!(
        "create  -> visible after {:?} ms",
        wait_for(&idx, &format!("{key}_a"), true)
    );
    std::fs::rename(&a, &c).unwrap();
    println!(
        "rename  -> new name visible after {:?} ms",
        wait_for(&idx, &format!("{key}_renamed"), true)
    );
    println!(
        "rename  -> old name gone after {:?} ms",
        wait_for(&idx, &format!("{key}_a"), false)
    );
    std::fs::write(&c, vec![0u8; 100_000]).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    let g = idx.load();
    let hit = g.search_first(&Query::parse(&format!("{key}_renamed")), 1);
    println!(
        "resize  -> indexed size {:?} (expect 100000)",
        hit.first().map(|&i| g.size(i))
    );
    std::fs::remove_file(&c).unwrap();
    println!(
        "delete  -> gone after {:?} ms   (total test {:.0}ms)",
        wait_for(&idx, &format!("{key}_renamed"), false),
        t.elapsed().as_secs_f64() * 1e3
    );
    stop.store(true, Ordering::Relaxed);
    match w.join().unwrap() {
        WatchEnd::Stopped => println!("watcher stopped cleanly"),
        WatchEnd::Invalidated(m) => println!("watcher invalidated: {m}"),
    }
}
