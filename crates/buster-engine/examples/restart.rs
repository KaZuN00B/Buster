//! Live check of the saved index (elevated): start, wait until ready, shut down (saves), start again, and compare.
//! Usage: restart [cache-file]
use buster_core::ScopeRules;
use buster_engine::{DriveConfig, Engine, EngineOptions, Status};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn run(cache: &std::path::Path, rules: ScopeRules, label: &str) -> (f64, u64, bool) {
    let ready: Arc<Mutex<Option<(f64, u64, bool)>>> = Arc::new(Mutex::new(None));
    let (r2, t0) = (ready.clone(), Instant::now());
    let e = Engine::start(
        EngineOptions {
            drives: DriveConfig::default(),
            rules,
            cache_path: Some(cache.to_path_buf()),
            app_version: "restart-test".into(),
            wait_for_setup: false,
        },
        move |s| {
            if let Status::Ready {
                records,
                from_cache,
                ..
            } = s
            {
                r2.lock().unwrap().get_or_insert((
                    t0.elapsed().as_secs_f64(),
                    *records,
                    *from_cache,
                ));
            }
        },
        || {},
        |_| {},
    );
    while ready.lock().unwrap().is_none() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let r = ready.lock().unwrap().unwrap();
    println!(
        "{label}: first Ready after {:.2} s, {} records, from_cache={}",
        r.0, r.1, r.2
    );
    std::thread::sleep(Duration::from_secs(4)); // let watchers replay and drive scans settle
    let t = Instant::now();
    e.shutdown();
    let live = e.generation().map_or(0, |g| g.len() as u64);
    println!(
        "{label}: shutdown+save took {:.2} s, {} live records, cache file {:.1} MB",
        t.elapsed().as_secs_f64(),
        live,
        std::fs::metadata(cache).map_or(0.0, |m| m.len() as f64 / 1e6)
    );
    std::thread::sleep(Duration::from_millis(1500));
    r
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("buster_restart_test.bin"));
    let _ = std::fs::remove_file(&path);
    run(&path, ScopeRules::default(), "cold start (no cache)");
    let (secs, n, cached) = run(&path, ScopeRules::default(), "second start");
    println!("=> second start from cache: {cached}, {secs:.2} s, {n} records");
    let rules = ScopeRules {
        skip_names: vec!["node_modules".into()],
        ..Default::default()
    };
    run(
        &path,
        rules,
        "third start, scope rules changed (cache must be refused)",
    );
    let _ = std::fs::remove_file(&path);
}
