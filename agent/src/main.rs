//! devres-agent: long-lived helper running inside a WSL distro (as root).
//! Reads one JSON command per line on stdin, answers one JSON line on stdout.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let stdin = io::stdin();
    let mut out = io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let id = req.get("id").cloned().unwrap_or(Value::Null);
        let resp = match handle(&req) {
            Ok(data) => json!({ "id": id, "ok": true, "data": data }),
            Err(e) => json!({ "id": id, "ok": false, "error": e }),
        };
        if writeln!(out, "{resp}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}

fn s<'a>(req: &'a Value, k: &str) -> Result<&'a str, String> {
    req.get(k).and_then(Value::as_str).ok_or_else(|| format!("missing '{k}'"))
}

fn handle(req: &Value) -> Result<Value, String> {
    match s(req, "cmd")? {
        "hello" => Ok(json!({
            "version": VERSION,
            "distro": std::env::var("WSL_DISTRO_NAME").unwrap_or_default(),
            "kernel": fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim(),
        })),
        "snapshot" => Ok(snapshot()),
        "du" => {
            let path = s(req, "path")?;
            // keep what the file map can draw: 1/20000 of the used space by default
            let min = req.get("min").and_then(Value::as_u64).unwrap_or_else(|| statvfs(path)["used"].as_u64().unwrap_or(0) / MAP_CELLS);
            Ok(du_tree(Path::new(path), min))
        }
        "caches" => Ok(Value::Array(find_caches())),
        "clean" => clean(s(req, "path")?).map(|freed| json!({ "freed": freed })),
        "drop_caches" => {
            let level = req.get("level").and_then(Value::as_u64).unwrap_or(3);
            if !(1..=3).contains(&level) {
                return Err("level must be 1..3".into());
            }
            unsafe { libc::sync() };
            fs::write("/proc/sys/vm/drop_caches", level.to_string()).map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        "fstrim" => run("fstrim", &["-av"]),
        "kill" => {
            let pid = req.get("pid").and_then(Value::as_i64).ok_or("missing pid")? as i32;
            let sig = if req.get("force").and_then(Value::as_bool) == Some(true) { libc::SIGKILL } else { libc::SIGTERM };
            if pid <= 1 || unsafe { libc::kill(pid, sig) } != 0 {
                return Err(io::Error::last_os_error().to_string());
            }
            Ok(json!({}))
        }
        "systemctl" => {
            let action = s(req, "action")?;
            let unit = s(req, "unit")?;
            if !["stop", "start", "disable", "enable", "restart"].contains(&action) {
                return Err("bad action".into());
            }
            if unit.is_empty() || !unit.chars().all(|c| c.is_ascii_alphanumeric() || "@._-:".contains(c)) {
                return Err("bad unit name".into());
            }
            run("systemctl", &[action, unit])
        }
        "docker" => {
            let method = s(req, "method")?;
            let path = s(req, "path")?;
            if !["GET", "POST", "DELETE"].contains(&method) || !path.starts_with('/') {
                return Err("bad docker request".into());
            }
            docker(method, path)
        }
        other => Err(format!("unknown cmd '{other}'")),
    }
}

fn run(prog: &str, args: &[&str]) -> Result<Value, String> {
    let o = Command::new(prog).args(args).output().map_err(|e| format!("{prog}: {e}"))?;
    let text = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
    if o.status.success() { Ok(json!({ "output": text })) } else { Err(text) }
}

// ---------- snapshot ----------

fn meminfo() -> HashMap<String, u64> {
    let mut m = HashMap::new();
    for l in fs::read_to_string("/proc/meminfo").unwrap_or_default().lines() {
        let mut it = l.split_whitespace();
        if let (Some(k), Some(v)) = (it.next(), it.next()) {
            if let Ok(v) = v.parse::<u64>() {
                m.insert(k.trim_end_matches(':').to_string(), v * 1024);
            }
        }
    }
    m
}

fn statvfs(path: &str) -> Value {
    let c = std::ffi::CString::new(path).unwrap();
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return Value::Null;
    }
    let f = st.f_frsize as u64;
    json!({ "total": st.f_blocks as u64 * f, "free": st.f_bavail as u64 * f, "used": (st.f_blocks - st.f_bfree) as u64 * f })
}

fn processes() -> Vec<Value> {
    let page = 4096u64;
    let mut v = Vec::new();
    let Ok(rd) = fs::read_dir("/proc") else { return v };
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(pid) = name.to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        let base = e.path();
        let Ok(stat) = fs::read_to_string(base.join("stat")) else { continue };
        // comm may contain spaces/parens: split at the last ')'
        let (Some(l), Some(r)) = (stat.find('('), stat.rfind(')')) else { continue };
        let comm = &stat[l + 1..r];
        let f: Vec<&str> = stat[r + 2..].split_whitespace().collect();
        if f.len() < 22 {
            continue;
        }
        let num = |i: usize| f[i].parse::<u64>().unwrap_or(0);
        let rss = fs::read_to_string(base.join("statm")).ok()
            .and_then(|t| t.split_whitespace().nth(1).and_then(|x| x.parse::<u64>().ok()))
            .unwrap_or(0) * page;
        if rss == 0 {
            continue; // kernel threads
        }
        let cmd = fs::read(base.join("cmdline")).unwrap_or_default();
        let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ").trim().to_string();
        let uid = fs::metadata(&base).map(|m| m.uid()).unwrap_or(0);
        v.push(json!({
            "pid": pid, "ppid": num(1), "name": comm, "cmd": cmd, "rss": rss, "uid": uid,
            "cpu_ticks": num(11) + num(12), "start_ticks": num(19),
        }));
    }
    v
}

fn read_u64(p: &Path) -> Option<u64> {
    fs::read_to_string(p).ok()?.trim().parse().ok()
}

fn services() -> Vec<Value> {
    let mut v = Vec::new();
    for slice in ["/sys/fs/cgroup/system.slice", "/sys/fs/cgroup/user.slice"] {
        let Ok(rd) = fs::read_dir(slice) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !(n.ends_with(".service") || n.ends_with(".slice") || n.ends_with(".scope")) {
                continue;
            }
            let p = e.path();
            let Some(mem) = read_u64(&p.join("memory.current")) else { continue };
            let stat = fs::read_to_string(p.join("memory.stat")).unwrap_or_default();
            let field = |k: &str| stat.lines().find_map(|l| l.strip_prefix(k).and_then(|x| x.trim().parse::<u64>().ok())).unwrap_or(0);
            let cpu = fs::read_to_string(p.join("cpu.stat")).unwrap_or_default()
                .lines().find_map(|l| l.strip_prefix("usage_usec ").and_then(|x| x.parse::<u64>().ok())).unwrap_or(0);
            v.push(json!({ "name": n, "mem": mem, "anon": field("anon "), "file": field("file "), "cpu_usec": cpu }));
        }
    }
    v
}

fn snapshot() -> Value {
    let m = meminfo();
    let g = |k: &str| m.get(k).copied().unwrap_or(0);
    let uptime = fs::read_to_string("/proc/uptime").ok()
        .and_then(|t| t.split_whitespace().next().and_then(|x| x.parse::<f64>().ok())).unwrap_or(0.0);
    json!({
        "mem": {
            "total": g("MemTotal"), "free": g("MemFree"), "available": g("MemAvailable"),
            "cached": g("Cached"), "buffers": g("Buffers"), "shmem": g("Shmem"),
            "slab_reclaimable": g("SReclaimable"), "slab": g("Slab"),
            "swap_total": g("SwapTotal"), "swap_free": g("SwapFree"),
        },
        "uptime": uptime,
        "clk_tck": unsafe { libc::sysconf(libc::_SC_CLK_TCK) },
        "procs": processes(),
        "services": services(),
        "root_df": statvfs("/"),
        "docker_sock": Path::new("/var/run/docker.sock").exists(),
    })
}

// ---------- disk ----------

const SKIP: &[&str] = &["/proc", "/sys", "/dev", "/run", "/mnt", "/usr/lib/wsl", "/tmp/.X11-unix"];

/// The file map shows about this many cells: anything smaller than total/MAP_CELLS is merged.
const MAP_CELLS: u64 = 20_000;
const MAX_KIDS: usize = 120;

fn du_tree(root: &Path, min: u64) -> Value {
    let dev = fs::symlink_metadata(root).map(|m| m.dev()).unwrap_or(0);
    du(root, dev, min.max(1))
}

/// Returns {name, path, size, dir, children?} at any depth; items under `min` bytes are merged into "…".
/// Same filesystem only, symlinks not followed.
fn du(p: &Path, dev: u64, min: u64) -> Value {
    let mut size = 0u64;
    let mut rest = 0u64;
    let mut kids = Vec::new();
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            let path = e.path();
            let Ok(md) = fs::symlink_metadata(&path) else { continue };
            if md.is_dir() {
                if md.dev() != dev || SKIP.iter().any(|s| path == Path::new(s)) {
                    continue;
                }
                let child = du(&path, dev, min);
                let sz = child["size"].as_u64().unwrap_or(0);
                size += sz;
                if sz >= min { kids.push(child) } else { rest += sz }
            } else {
                let sz = md.blocks() * 512;
                size += sz;
                if sz >= min { kids.push(json!({ "name": e.file_name().to_string_lossy(), "path": path, "size": sz })) } else { rest += sz }
            }
        }
    }
    kids.sort_by_key(|k| std::cmp::Reverse(k["size"].as_u64().unwrap_or(0)));
    if kids.len() > MAX_KIDS {
        rest += kids[MAX_KIDS..].iter().map(|k| k["size"].as_u64().unwrap_or(0)).sum::<u64>();
        kids.truncate(MAX_KIDS);
    }
    if rest > 0 && !kids.is_empty() {
        kids.push(json!({ "name": "…", "path": Value::Null, "size": rest }));
    }
    let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "/".into());
    let mut v = json!({ "name": name, "path": p, "size": size, "dir": true });
    if !kids.is_empty() {
        v["children"] = Value::Array(kids);
    }
    v
}

fn dir_size(p: &Path, dev: u64) -> (u64, i64) {
    let mut size = 0;
    let mut newest = fs::symlink_metadata(p).map(|m| m.mtime()).unwrap_or(0);
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            if md.dev() != dev {
                continue;
            }
            newest = newest.max(md.mtime());
            if md.file_type().is_dir() {
                stack.push(e.path());
            } else {
                size += md.blocks() * 512;
            }
        }
    }
    (size, newest)
}

/// Tool installs whose node_modules/target are the tool itself, not a cache: never offered, never deleted.
const TOOL_DIRS: &[&str] = &["/.vscode-server/", "/.vscode-remote/", "/.cursor-server/", "/.windsurf-server/", "/.nvm/", "/.volta/", "/.fnm/", "/.local/share/pnpm/", "/lib/node_modules/", "/.rustup/", "/.pyenv/", "/.local/lib/"];

/// Directories DevRes may delete: (matcher, kind).
fn cache_kind(p: &Path) -> Option<&'static str> {
    let full = format!("{}/", p.display());
    if TOOL_DIRS.iter().any(|t| full.contains(t)) {
        return None;
    }
    let name = p.file_name()?.to_str()?;
    let parent = p.parent()?;
    match name {
        "node_modules" if parent.join("package.json").exists() => Some("node_modules"),
        "target" if parent.join("Cargo.toml").exists() => Some("rust_target"),
        ".venv" | "venv" if p.join("pyvenv.cfg").exists() => Some("python_venv"),
        ".next" | ".nuxt" | ".turbo" | ".parcel-cache" if parent.join("package.json").exists() => Some("build_cache"),
        ".cache" if is_home(parent) => Some("user_cache"),
        "_cacache" if parent.file_name()? == ".npm" => Some("npm_cache"),
        "registry" if parent.file_name()? == ".cargo" => Some("cargo_registry"),
        _ => None,
    }
}

fn is_home(p: &Path) -> bool {
    p == Path::new("/root") || (p.parent() == Some(Path::new("/home")))
}

fn homes() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir("/home").into_iter().flatten().flatten().map(|e| e.path()).collect();
    v.push("/root".into());
    v
}

fn find_caches() -> Vec<Value> {
    let mut found = Vec::new();
    for home in homes() {
        let dev = fs::symlink_metadata(&home).map(|m| m.dev()).unwrap_or(0);
        // (dir, depth)
        let mut stack = vec![(home.clone(), 0u32)];
        while let Some((d, depth)) = stack.pop() {
            let Ok(rd) = fs::read_dir(&d) else { continue };
            for e in rd.flatten() {
                let path = e.path();
                let Ok(md) = fs::symlink_metadata(&path) else { continue };
                if !md.is_dir() || md.dev() != dev {
                    continue;
                }
                if let Some(kind) = cache_kind(&path) {
                    let (size, newest) = dir_size(&path, dev);
                    if size >= 1 << 20 {
                        found.push(json!({ "path": path, "kind": kind, "size": size, "mtime": newest }));
                    }
                } else if depth < 7 && !path.file_name().map_or(false, |n| n == ".git") {
                    stack.push((path, depth + 1));
                }
            }
        }
    }
    found
}

fn clean(path: &str) -> Result<u64, String> {
    let p = Path::new(path);
    if !p.is_absolute() || path.contains("/../") || path.ends_with("/..") {
        return Err("path must be absolute and normalized".into());
    }
    if !homes().iter().any(|h| p.starts_with(h) && p != h) {
        return Err("only paths inside home directories".into());
    }
    let md = fs::symlink_metadata(p).map_err(|e| e.to_string())?;
    if !md.is_dir() || cache_kind(p).is_none() {
        return Err("not a known cache directory".into());
    }
    let (size, _) = dir_size(p, md.dev());
    fs::remove_dir_all(p).map_err(|e| e.to_string())?;
    Ok(size)
}

// ---------- docker over the unix socket ----------

fn docker(method: &str, path: &str) -> Result<Value, String> {
    let mut sock = UnixStream::connect("/var/run/docker.sock").map_err(|e| e.to_string())?;
    write!(sock, "{method} {path} HTTP/1.0\r\nHost: docker\r\nContent-Length: 0\r\n\r\n").map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let (head, body) = text.split_once("\r\n\r\n").ok_or("bad http response")?;
    let status: u16 = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    Ok(json!({ "status": status, "body": body }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_refuses_outside_home_and_non_caches() {
        assert!(clean("/etc").is_err());
        assert!(clean("relative/node_modules").is_err());
        let root = std::env::temp_dir().join(format!("devres-du-{}", std::process::id()));
        fs::create_dir_all(root.join("a/b/c/d/e")).unwrap();
        fs::write(root.join("a/b/c/d/e/big.bin"), vec![1u8; 64 * 1024]).unwrap();
        fs::write(root.join("tiny.txt"), b"x").unwrap();
        let v = du_tree(&root, 16 * 1024);
        fs::remove_dir_all(&root).unwrap();
        // deep file kept at any depth, tiny file merged into "…"
        assert_eq!(v["children"][0]["children"][0]["children"][0]["children"][0]["children"][0]["children"][0]["name"], "big.bin");
        assert_eq!(v["children"].as_array().unwrap().last().unwrap()["name"], "…");
        assert!(clean("/home/x/../../etc").is_err());
        assert!(clean("/root").is_err());
        assert_eq!(cache_kind(Path::new("/home/u/.vscode-server/bin/x/node_modules")), None);
        assert_eq!(cache_kind(Path::new("/home/u/.nvm/versions/node/v24/lib/node_modules/npm/node_modules")), None);
    }
}
