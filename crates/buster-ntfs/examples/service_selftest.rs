//! Check the background-service pipe against reading the volume directly (run elevated, on a scratch NTFS volume):
//! `cargo run -p buster-ntfs --example service_selftest -- V`
//!
//! It serves the pipe from this process, then through `Remote` scans the volume, compares the records with a direct
//! scan, follows the journal while a file is created and renamed, and checks that a stop is honoured quickly.

use buster_core::{FileRecord, RecordSink};
use buster_ntfs::service::{serve, wake};
use buster_ntfs::{service_available, JournalState, Remote, Volume, WatchEnd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Collect(Vec<(u8, u64, u64, String, u64, u64, u64, u32)>);

impl RecordSink for Collect {
    fn push(&mut self, r: &FileRecord) -> bool {
        self.0.push((
            r.volume,
            r.file_id,
            r.parent_id,
            r.name.to_string(),
            r.size,
            r.mtime,
            r.ctime,
            r.attrs,
        ));
        true
    }
}

fn main() {
    let letter = std::env::args()
        .nth(1)
        .and_then(|a| a.bytes().next())
        .expect("usage: service_selftest <drive letter>")
        .to_ascii_uppercase();
    let mut bad = 0;
    let mut check = |name: &str, ok: bool| {
        println!("{} {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            bad += 1;
        }
    };

    let stop = Arc::new(AtomicBool::new(false));
    let server = {
        let stop = stop.clone();
        std::thread::spawn(move || serve(stop))
    };
    let t = Instant::now();
    while !service_available() && t.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(50));
    }
    check("the service answers a ping", service_available());

    let mut local = Volume::open(letter).expect("open the volume directly (run elevated)");
    let mut remote = Remote::open(letter).expect("open through the service");
    check("same serial number", remote.serial() == local.serial());
    check(
        "same size estimate",
        remote.estimated_records() == local.estimated_records(),
    );
    check(
        "a letter that is not a volume is refused",
        Remote::open(b'Q').is_err() || Volume::open(b'Q').is_ok(),
    );

    let mut a = Collect::default();
    let mut b = Collect::default();
    let progress_calls = Mutex::new(0u32);
    let ja = local.scan(&mut a, &|_, _| {}).unwrap();
    let jb = remote
        .scan(&mut b, &|_, _| *progress_calls.lock().unwrap() += 1)
        .unwrap();
    a.0.sort();
    b.0.sort();
    check(
        &format!(
            "a scan through the service gives the same {} records",
            a.0.len()
        ),
        a.0 == b.0 && !a.0.is_empty(),
    );
    check("and the same journal id", ja.journal_id == jb.journal_id);
    check("a saved position can be resumed", remote.can_resume(&jb));
    check(
        "a position from another journal cannot",
        !remote.can_resume(&JournalState {
            journal_id: jb.journal_id ^ 1,
            next_usn: jb.next_usn,
        }),
    );

    // follow the journal while files change
    let root = format!("{}:\\", letter as char);
    let created = format!("{root}selftest_created.txt");
    let renamed = format!("{root}selftest_renamed.txt");
    let _ = std::fs::remove_file(&created);
    let _ = std::fs::remove_file(&renamed);
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let watch_stop = Arc::new(AtomicBool::new(false));
    let h = {
        let (seen, watch_stop) = (seen.clone(), watch_stop.clone());
        let remote = Remote::open(letter).unwrap();
        std::thread::spawn(move || {
            remote.watch(jb, &watch_stop, |changes, _| {
                for (_, recs) in changes {
                    for r in recs {
                        seen.lock().unwrap().push(r.name);
                    }
                }
            })
        })
    };
    std::thread::sleep(Duration::from_millis(1500));
    std::fs::write(&created, "x").unwrap();
    std::thread::sleep(Duration::from_millis(500));
    std::fs::rename(&created, &renamed).unwrap();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(15)
        && !seen
            .lock()
            .unwrap()
            .iter()
            .any(|n| n == "selftest_renamed.txt")
    {
        std::thread::sleep(Duration::from_millis(100));
    }
    let names = seen.lock().unwrap().clone();
    check(
        &format!("the watch reports the new file and the rename ({names:?})"),
        names.iter().any(|n| n == "selftest_renamed.txt"),
    );
    let t = Instant::now();
    watch_stop.store(true, Ordering::Relaxed);
    let end = h.join().unwrap();
    check(
        &format!("a stop ends the watch quickly ({:?})", t.elapsed()),
        matches!(end, WatchEnd::Stopped) && t.elapsed() < Duration::from_secs(2),
    );
    let _ = std::fs::remove_file(&renamed);

    // an invalid position ends the watch with a reason instead of hanging
    let end = Remote::open(letter).unwrap().watch(
        JournalState {
            journal_id: jb.journal_id ^ 1,
            next_usn: 0,
        },
        &AtomicBool::new(false),
        |_, _| {},
    );
    check(
        "a wrong journal id is reported",
        matches!(end, WatchEnd::Invalidated(_)),
    );

    stop.store(true, Ordering::Relaxed);
    wake();
    let _ = server.join();
    println!("{}", if bad == 0 { "ALL OK" } else { "FAILED" });
    std::process::exit(bad.min(1));
}
