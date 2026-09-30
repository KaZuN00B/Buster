//! Usage: thumbtest <size> <out_dir> <file>...   Writes PNGs and reports whether each is a real thumbnail or an icon.
use std::time::Instant;

fn main() {
    let mut a = std::env::args().skip(1);
    let size: u32 = a.next().unwrap().parse().unwrap();
    let out = a.next().unwrap();
    buster_thumb::init_thread();
    for (i, f) in a.enumerate() {
        let t = Instant::now();
        match buster_thumb::render(
            &f,
            size,
            std::fs::metadata(&f).map(|m| m.is_dir()).unwrap_or(false),
        ) {
            Ok((png, kind)) => {
                let name = format!("{out}/t{i}.png");
                std::fs::write(&name, &png).unwrap();
                println!(
                    "{kind:?} {:>6} B {:>6.1} ms  {f}  -> {name}",
                    png.len(),
                    t.elapsed().as_secs_f64() * 1e3
                );
            }
            Err(e) => println!("ERR {e}  {f}"),
        }
    }
}
