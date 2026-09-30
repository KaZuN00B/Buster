//! Journal invalidation test on a scratch volume. Usage (elevated): invalidate.exe V
//! Expects the caller to run `fsutil usn deletejournal /d V:` while this waits.
use buster_core::Builder;
use buster_ntfs::{Volume, WatchEnd};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() {
    let letter = std::env::args().nth(1).unwrap().as_bytes()[0];
    let mut vol = Volume::open(letter).expect("open");
    let mut b = Builder::default();
    let js = vol.scan(&mut b, &|_, _| {}).expect("scan");
    let snap = b.finish();
    println!("scanned {} records, journal {js:?}", snap.len());
    let v = Volume::open(letter).unwrap();
    let stop = AtomicBool::new(false);
    println!("watching; delete the journal now");
    let t = Instant::now();
    match v.watch(js, &stop, |c, _| println!("batch of {} changes", c.len())) {
        WatchEnd::Invalidated(m) => {
            println!("INVALIDATED after {:.1}s: {m}", t.elapsed().as_secs_f64())
        }
        WatchEnd::Stopped => println!("stopped (unexpected)"),
    }
}
