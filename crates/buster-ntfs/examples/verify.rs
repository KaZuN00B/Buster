//! Oracle: compare MFT scan with a std::fs directory walk. Usage (elevated): verify.exe V [skip_prefix...]
use buster_core::{Builder, Index};
use buster_ntfs::Volume;
use std::collections::HashSet;

fn walk(dir: &std::path::Path, out: &mut HashSet<String>, skip: &[String]) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let key = p.to_string_lossy().to_lowercase();
        if skip.iter().any(|s| key.starts_with(s)) {
            continue;
        }
        let is_dir = e
            .file_type()
            .map(|t| t.is_dir() && !t.is_symlink())
            .unwrap_or(false);
        out.insert(key);
        if is_dir {
            walk(&p, out, skip);
        }
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let letter = args.next().unwrap().as_bytes()[0];
    let skip: Vec<String> = args.map(|s| s.to_lowercase()).collect();
    let mut vol = Volume::open(letter).expect("open");
    let mut b = Builder::default();
    vol.scan(&mut b, &|_, _| {}).expect("scan");
    let idx = Index::new(b.finish());
    let g = idx.load();
    let root = format!("{}:\\", letter as char);
    let mut disk = HashSet::new();
    walk(std::path::Path::new(&root), &mut disk, &skip);
    let mut index_paths = HashSet::new();
    for i in 0..g.len() as u32 {
        if g.file_id(i) < 24 && g.file_id(i) != 5 {
            continue;
        }
        let p = g.path(i).to_lowercase();
        if p.len() > 3 && !skip.iter().any(|s| p.starts_with(s)) {
            index_paths.insert(p);
        }
    }
    let missing: Vec<&String> = disk.difference(&index_paths).collect();
    let extra: Vec<&String> = index_paths.difference(&disk).collect();
    println!(
        "disk walk={} index={}  on-disk-but-not-indexed={}  indexed-but-not-on-disk={}",
        disk.len(),
        index_paths.len(),
        missing.len(),
        extra.len()
    );
    for m in missing.iter().take(8) {
        println!("  missing: {m}");
    }
    for m in extra.iter().take(8) {
        println!("  extra:   {m}");
    }
}
