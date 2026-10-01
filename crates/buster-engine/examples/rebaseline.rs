//! Prints engine status and drive-list transitions. Delete a volume's USN journal, or plug and unplug a drive, while it
//! runs to watch re-baselining and drive hot-plug handling. Usage: rebaseline [seconds]
use buster_core::ScopeRules;
use buster_engine::{DriveConfig, Engine, EngineOptions, Status};
use std::time::{Duration, Instant};

fn main() {
    let secs: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let t0 = Instant::now();
    let e = Engine::start(
        EngineOptions {
            drives: DriveConfig::default(),
            rules: ScopeRules::default(),
            cache_path: None,
            app_version: "dev".into(),
            wait_for_setup: false,
        },
        move |s| match s {
            Status::Scanning { done, total, .. } if done % 50 != 0 && *done < *total => {}
            s => println!("[{:6.1}s] {s:?}", t0.elapsed().as_secs_f64()),
        },
        || {},
        move |v| {
            let line: Vec<String> = v
                .iter()
                .map(|d| format!("{}={}/{}:{}", d.letter, d.method, d.state, d.files))
                .collect();
            println!(
                "[{:6.1}s] drives: {}",
                t0.elapsed().as_secs_f64(),
                line.join("  ")
            );
        },
    );
    std::thread::sleep(Duration::from_secs(secs));
    if let Some(g) = e.generation() {
        println!("final: {} live records", g.len());
    }
    e.stop();
    std::thread::sleep(Duration::from_millis(1500));
}
