//! Folder-size scan of a Windows path (tree for the treemap).

use serde_json::{json, Value};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

const REPARSE_POINT: u32 = 0x400;
const MAX_CHILDREN: usize = 40;

pub fn scan(root: &Path, depth: u32, exclusions: &[String], progress: &AtomicU64) -> Value {
    let excl: Vec<String> = exclusions.iter().map(|e| e.trim_end_matches('\\').to_lowercase()).collect();
    walk(root, depth, &excl, progress, true)
}

fn walk(p: &Path, depth: u32, excl: &[String], progress: &AtomicU64, parallel: bool) -> Value {
    let mut size = 0u64;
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
            if depth > 0 && md.len() > 0 {
                kids.push(json!({ "name": e.file_name().to_string_lossy(), "path": path, "size": md.len() }));
            }
        }
    }
    let children: Vec<Value> = if parallel {
        std::thread::scope(|s| {
            let hs: Vec<_> = dirs.iter().map(|d| s.spawn(|| walk(d, depth.saturating_sub(1), excl, progress, false))).collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        })
    } else {
        dirs.iter().map(|d| walk(d, depth.saturating_sub(1), excl, progress, false)).collect()
    };
    for mut c in children {
        size += c["size"].as_u64().unwrap_or(0);
        if depth > 0 {
            kids.push(c);
        } else if let Some(o) = c.as_object_mut() {
            o.remove("children");
        }
    }
    kids.sort_by_key(|k| std::cmp::Reverse(k["size"].as_u64().unwrap_or(0)));
    if kids.len() > MAX_CHILDREN {
        let rest: u64 = kids[MAX_CHILDREN..].iter().map(|k| k["size"].as_u64().unwrap_or(0)).sum();
        kids.truncate(MAX_CHILDREN);
        kids.push(json!({ "name": "…", "path": null, "size": rest }));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.display().to_string());
    let mut v = json!({ "name": name, "path": p, "size": size });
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
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/f.bin"), vec![0u8; 5000]).unwrap();
        std::fs::write(root.join("g.bin"), vec![0u8; 100]).unwrap();
        let p = std::sync::atomic::AtomicU64::new(0);
        let v = super::scan(&root, 3, &[], &p);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(v["size"].as_u64(), Some(5100));
        assert_eq!(v["children"][0]["name"], "a");
    }
}
