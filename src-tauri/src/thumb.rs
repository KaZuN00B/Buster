//! Thumbnail worker pool + cache behind the `bthumb://` protocol.
//! Newest request first (LIFO) so tiles the user is looking at beat tiles already scrolled past.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::SystemTime;

const WORKERS: usize = 4;
const MAX_QUEUE: usize = 400;
const CACHE_BYTES: usize = 160 << 20;

pub struct Job {
    pub path: String,
    pub size: u32,
    pub icon_only: bool,
    pub seq: u64,
    pub respond: Box<dyn FnOnce(Option<Arc<Vec<u8>>>) + Send>,
}

#[derive(Default)]
struct Cache {
    map: HashMap<(String, u32, u128), Arc<Vec<u8>>>,
    order: VecDeque<(String, u32, u128)>,
    bytes: usize,
}

pub struct Pool {
    queue: Mutex<Vec<Job>>,
    cv: Condvar,
    cache: Mutex<Cache>,
    latest_seq: Arc<AtomicU64>,
}

impl Pool {
    pub fn new(latest_seq: Arc<AtomicU64>) -> Arc<Pool> {
        let p = Arc::new(Pool {
            queue: Mutex::new(Vec::new()),
            cv: Condvar::new(),
            cache: Mutex::new(Cache::default()),
            latest_seq,
        });
        for i in 0..WORKERS {
            let p = p.clone();
            std::thread::Builder::new()
                .name(format!("buster-thumb-{i}"))
                .spawn(move || p.worker())
                .expect("spawn thumb worker");
        }
        p
    }

    pub fn submit(&self, job: Job) {
        let mut q = self.queue.lock().unwrap();
        if q.len() >= MAX_QUEUE {
            let dropped = q.remove(0); // oldest request is the least likely to still be on screen
            drop(q);
            (dropped.respond)(None);
            q = self.queue.lock().unwrap();
        }
        q.push(job);
        self.cv.notify_one();
    }

    fn worker(&self) {
        buster_thumb::init_thread();
        loop {
            let job = {
                let mut q = self.queue.lock().unwrap();
                loop {
                    if let Some(j) = q.pop() {
                        break j;
                    }
                    q = self.cv.wait(q).unwrap();
                }
            };
            if job.seq != self.latest_seq.load(Ordering::SeqCst) {
                (job.respond)(None); // the list this tile belonged to is gone
                continue;
            }
            let mtime = std::fs::metadata(&job.path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            let key = (job.path.clone(), job.size, mtime);
            if let Some(hit) = self.cache.lock().unwrap().map.get(&key).cloned() {
                (job.respond)(Some(hit));
                continue;
            }
            let out = buster_thumb::render(&job.path, job.size, job.icon_only)
                .ok()
                .map(|(png, _)| Arc::new(png));
            if let Some(png) = &out {
                self.insert(key, png.clone());
            }
            (job.respond)(out);
        }
    }

    fn insert(&self, key: (String, u32, u128), png: Arc<Vec<u8>>) {
        let mut c = self.cache.lock().unwrap();
        c.bytes += png.len();
        c.order.push_back(key.clone());
        if let Some(old) = c.map.insert(key, png) {
            c.bytes -= old.len();
        }
        while c.bytes > CACHE_BYTES {
            let Some(k) = c.order.pop_front() else { break };
            if let Some(v) = c.map.remove(&k) {
                c.bytes -= v.len();
            }
        }
    }
}
