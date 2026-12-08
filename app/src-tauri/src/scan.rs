//! Folder-size scan of a Windows path (tree for the treemap).

use serde_json::{json, Value};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const REPARSE_POINT: u32 = 0x400;
const MAX_KIDS: usize = 120;
/// The file map shows about this many cells: anything smaller than total/MAP_CELLS is merged.
pub const MAP_CELLS: u64 = 20_000;

/// Size tree of a folder at any depth; files and folders under `min` bytes are merged into "…".
pub fn scan(root: &Path, min: u64, exclusions: &[String], progress: &AtomicU64) -> Value {
    let excl: Vec<String> = exclusions.iter().map(|e| e.trim_end_matches('\\').to_lowercase()).collect();
    walk(root, min.max(1), &excl, progress, true)
}

fn walk(p: &Path, min: u64, excl: &[String], progress: &AtomicU64, parallel: bool) -> Value {
    let mut size = 0u64;
    let mut rest = 0u64;
    let mut kids = Vec::new();
    let mut dirs = Vec::new();
    for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
        let path = e.path();
        let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
        progress.fetch_add(1, Ordering::Relaxed);
        if md.file_attributes() & REPARSE_POINT != 0 {
            continue; // junctions/symlinks: would double count or loop
        }
        if md.is_dir() {
            if !excl.contains(&path.display().to_string().to_lowercase()) {
                dirs.push(path);
            }
        } else {
            size += md.len();
            if md.len() >= min {
                kids.push(json!({ "name": e.file_name().to_string_lossy(), "path": path, "size": md.len() }));
            } else {
                rest += md.len();
            }
        }
    }
    let children: Vec<Value> = if parallel {
        std::thread::scope(|s| {
            let hs: Vec<_> = dirs.iter().map(|d| s.spawn(|| walk(d, min, excl, progress, false))).collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        })
    } else {
        dirs.iter().map(|d| walk(d, min, excl, progress, false)).collect()
    };
    for c in children {
        let sz = c["size"].as_u64().unwrap_or(0);
        size += sz;
        if sz >= min { kids.push(c) } else { rest += sz }
    }
    kids.sort_by_key(|k| std::cmp::Reverse(k["size"].as_u64().unwrap_or(0)));
    if kids.len() > MAX_KIDS {
        rest += kids[MAX_KIDS..].iter().map(|k| k["size"].as_u64().unwrap_or(0)).sum::<u64>();
        kids.truncate(MAX_KIDS);
    }
    if rest > 0 && !kids.is_empty() {
        kids.push(json!({ "name": "…", "path": null, "size": rest }));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
    let mut v = json!({ "name": name, "path": p, "size": size, "dir": true });
    if !kids.is_empty() {
        v["children"] = Value::Array(kids);
    }
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn scans_a_temp_tree() {
        let root = std::env::temp_dir().join(format!("devres-scan-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/b/c/d/e")).unwrap();
        std::fs::write(root.join("a/b/c/d/e/f.bin"), vec![0u8; 5000]).unwrap();
        std::fs::write(root.join("g.bin"), vec![0u8; 100]).unwrap();
        let p = std::sync::atomic::AtomicU64::new(0);
        let v = super::scan(&root, 1000, &[], &p);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(v["size"].as_u64(), Some(5100));
        assert_eq!(v["children"][0]["name"], "a");
        // big file kept at any depth, small one merged into "…"
        assert_eq!(v["children"][0]["children"][0]["children"][0]["children"][0]["children"][0]["children"][0]["name"], "f.bin");
        assert_eq!(v["children"][1]["name"], "…");
    }
}
