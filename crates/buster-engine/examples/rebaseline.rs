//! Prints engine status transitions. Delete a volume's USN journal while it runs to see re-baselining.
use buster_engine::{Engine, Status};
use std::time::{Duration, Instant};

fn main() {
    let t0 = Instant::now();
    let e = Engine::start(
        move |s| match s {
            Status::Scanning {
                volume,
                done,
                total,
                ..
            } if done % 50 != 0 && *done < *total => {}
            s => println!("[{:6.1}s] {s:?}", t0.elapsed().as_secs_f64()),
        },
        || {},
    );
    std::thread::sleep(Duration::from_secs(40));
    if let Some(g) = e.generation() {
        println!("final: {} live records", g.len());
    }
    e.stop();
    std::thread::sleep(Duration::from_millis(1500));
}
