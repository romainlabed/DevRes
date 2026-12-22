//! What the AI (assistant panel and MCP server) can read and do, in one place.
//! Actions only come from DevRes's own findings ("offers"): an agent names an offer id, never a path or a command.

use crate::collector::State;
use crate::settings::Ai;
use crate::{agent, candidates, docker, elevated, history, wsl};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

type R<T> = Result<T, String>;
const DAY: i64 = 86400;
const GB: f64 = 1_073_741_824.0;

// ---------- risk and policy ----------

/// (level, sensitive category). safe: comes back on its own; risky: stops or deletes something you may want;
/// sensitive: data loss or a stopped WSL, gated by its own "always ask" switch.
pub fn level(a: &Value) -> (&'static str, Option<&'static str>) {
    match (a["type"].as_str().unwrap_or(""), a["kind"].as_str().unwrap_or("")) {
        ("drop_caches" | "clean" | "fstrim" | "priority", _) => ("safe", None),
        ("docker", "build_cache" | "image") => ("safe", None),
        ("docker", "volume") => ("sensitive", Some("docker_volume")),
        ("docker", _) | ("systemctl", _) | ("win_close", _) | ("kill", _) => ("risky", None),
        ("win_kill", _) => ("sensitive", Some("force_kill")),
        ("sparse" | "compact", _) => ("sensitive", Some("wsl_stop")),
        ("trash", _) if a["duplicate"] == true => ("sensitive", Some("duplicates")),
        ("trash", _) => ("safe", None),
        _ => ("sensitive", Some("unknown")),
    }
}

/// Does this action need a yes in the assistant panel before it runs?
pub fn needs_confirm(cfg: &Ai, a: &Value) -> bool {
    match level(a) {
        ("safe", _) => cfg.autonomy == "ask",
        ("risky", _) => cfg.autonomy != "all",
        (_, cat) => cfg.autonomy != "all" || cfg.always_confirm(cat.unwrap_or("unknown")),
    }
}

/// MCP: the client approves its own tool calls; sensitive ones also ask the person through elicitation.
/// Stopping WSL is refused: the coding session calling us usually runs inside it.
pub enum McpPolicy {
    Allow,
    Elicit,
    Forbid(&'static str),
}
pub fn mcp_policy(cfg: &Ai, a: &Value) -> McpPolicy {
    if matches!(a["type"].as_str(), Some("win_close" | "win_kill" | "kill")) {
        return McpPolicy::Elicit; // the calling coding session may be one of these processes (VS Code, a terminal)
    }
    match level(a) {
        (_, Some("wsl_stop")) => McpPolicy::Forbid("stops WSL: only from the Atlas window"),
        (_, Some("unknown")) => McpPolicy::Forbid("unknown action"),
        ("sensitive", Some(cat)) if cfg.always_confirm(cat) => McpPolicy::Elicit,
        _ => McpPolicy::Allow,
    }
}

// ---------- offers ----------

/// Adds level/category and remembers the offer so an agent can name it by id.
fn register(st: &State, items: Vec<Value>) -> Vec<Value> {
    let cfg = st.settings.read().unwrap().ai.clone();
    let mut offers = st.offers.lock().unwrap();
    items
        .into_iter()
        .map(|mut o| {
            let (lv, cat) = level(&o["action"]);
            o["level"] = json!(lv);
            o["category"] = json!(cat);
            o["confirm"] = json!(needs_confirm(&cfg, &o["action"]));
            offers.insert(o["id"].as_str().unwrap_or("").to_string(), o.clone());
            o
        })
        .collect()
}

pub fn offer(st: &State, id: &str) -> Option<Value> {
    st.offers.lock().unwrap().get(id).cloned()
}

fn gb(b: u64) -> f64 {
    (b as f64 / GB * 100.0).round() / 100.0
}

/// What the model sees of an offer: no full Windows path in strict masking.
fn for_model(o: &Value, strict: bool) -> Value {
    let mut label = o["label"].as_str().unwrap_or("").to_string();
    if strict && o["action"]["type"] == "trash" {
        label = Path::new(&label).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or(label);
    }
    json!({
        "id": o["id"], "kind": o["kind"], "resource": o["resource"], "name": label,
        "detail": if strict && o["action"]["type"] == "trash" { Value::Null } else { o["detail"].clone() },
        "gain_gb": gb(o["gain"].as_u64().unwrap_or(0)), "idle_days": o["idle_secs"].as_i64().map(|s| s / DAY),
        "level": o["level"], "needs_confirmation": o["confirm"],
    })
}

// ---------- read tools ----------

pub fn overview(st: &State) -> Value {
    let cfg = st.settings.read().unwrap().ai.clone();
    crate::ai::payload(st, &cfg)
}

pub fn list_cleanups(st: &State) -> Value {
    let c = candidates::compute(st);
    let strict = st.settings.read().unwrap().ai.masking != "args";
    // uninstalling stays in the DevRes window, with its warnings: never an AI offer
    let items = register(st, c["items"].as_array().cloned().unwrap_or_default().into_iter().filter(|o| o["action"]["type"] != "uninstall").collect());
    json!({
        "observed_days": c["observed_secs"].as_i64().unwrap_or(0) / DAY,
        "items": items.iter().take(60).map(|o| for_model(o, strict)).collect::<Vec<_>>(),
    })
}

/// Known package caches on the Windows side: (kind, folder).
fn win_caches() -> Vec<(&'static str, PathBuf)> {
    let home = std::env::var("USERPROFILE").map(PathBuf::from);
    let local = std::env::var("LOCALAPPDATA").map(PathBuf::from);
    let mut out = Vec::new();
    if let Ok(l) = &local {
        for (k, p) in [("npm_cache", "npm-cache"), ("pip_cache", "pip\\Cache"), ("yarn_cache", "Yarn\\Cache"), ("go_build", "go-build")] {
            out.push((k, l.join(p)));
        }
    }
    if let Ok(h) = &home {
        for (k, p) in [("gradle_cache", ".gradle\\caches"), ("maven_repo", ".m2\\repository"), ("nuget_packages", ".nuget\\packages"), ("cargo_registry", ".cargo\\registry")] {
            out.push((k, h.join(p)));
        }
    }
    out.into_iter().filter(|(_, p)| p.is_dir()).collect()
}

/// Size and newest modification time (unix secs) of a folder, junctions skipped.
pub fn dir_stats(p: &Path) -> (u64, i64) {
    let (mut size, mut newest) = (0u64, 0i64);
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
            if md.file_attributes() & 0x400 != 0 {
                continue;
            }
            let m = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            newest = newest.max(m);
            if md.is_dir() {
                stack.push(e.path());
            } else {
                size += md.len();
            }
        }
    }
    (size, newest)
}

/// Dev caches (WSL distros and Windows) untouched for `min_idle_days`.
pub fn find_dev_caches(st: &State, min_idle_days: i64, distro: Option<&str>) -> Value {
    let now = history::now();
    let min_idle = min_idle_days.max(0) * DAY;
    let mut items = Vec::new();
    let mut errors = Vec::new();
    let distros: Vec<String> = wsl::list().into_iter().filter(|d| d.running && d.version == 2).map(|d| d.name).filter(|d| distro.is_none_or(|x| x == d)).collect();
    for d in &distros {
        match agent::oneshot(d, json!({ "cmd": "caches" })) {
            Ok(list) => {
                let _ = history::save_scan(&st.db.lock().unwrap(), &format!("caches:{d}"), &list);
                for c in list.as_array().into_iter().flatten() {
                    let idle = c["mtime"].as_i64().map(|t| now - t);
                    let size = c["size"].as_u64().unwrap_or(0);
                    if idle.unwrap_or(0) >= min_idle && size > 20 << 20 {
                        let path = c["path"].as_str().unwrap_or("").to_string();
                        items.push(candidates::item("dev_cache", "disk", path.clone(), format!("{} · {d}", c["kind"].as_str().unwrap_or("")), size, idle,
                            json!({ "type": "clean", "distro": d, "path": path })));
                    }
                }
            }
            Err(e) => errors.push(format!("{d}: {e}")),
        }
    }
    if distro.is_none() {
        for (kind, p) in win_caches() {
            let (size, newest) = dir_stats(&p);
            let idle = now - newest;
            if idle >= min_idle && size > 20 << 20 {
                let path = p.display().to_string();
                items.push(candidates::item("win_cache", "disk", path.clone(), format!("{kind} · Windows"), size, Some(idle), json!({ "type": "trash", "path": path })));
            }
        }
    }
    items.sort_by_key(|c| std::cmp::Reverse(c["gain"].as_u64().unwrap_or(0)));
    let strict = st.settings.read().unwrap().ai.masking != "args";
    let items = register(st, items);
    json!({ "min_idle_days": min_idle_days, "distros": distros, "errors": errors, "items": items.iter().map(|o| for_model(o, strict)).collect::<Vec<_>>() })
}

/// Where a Windows app is in the CPU priority lists: first | slow | normal.
fn priority_of(st: &State, name: &str) -> &'static str {
    let s = st.settings.read().unwrap();
    let has = |l: &[String]| l.iter().any(|n| n.eq_ignore_ascii_case(name));
    if has(&s.cpu.protect) { "first" } else if has(&s.cpu.slow) { "slow" } else { "normal" }
}

/// Puts a Windows app in a priority list (priority.rs applies it within 5 s), or takes it out of both.
pub fn set_priority(st: &State, name: &str, to: &str) -> R<()> {
    let name = name.to_lowercase();
    if name.is_empty() || crate::winsys::protected_name(&name) {
        return Err(format!("{name}: system process, protected"));
    }
    let mut s = st.settings.write().unwrap();
    let mut new = s.clone();
    new.cpu.protect.retain(|n| *n != name);
    new.cpu.slow.retain(|n| *n != name);
    match to {
        "first" => new.cpu.protect.push(name),
        "slow" => new.cpu.slow.push(name),
        "normal" => {}
        _ => return Err(format!("unknown priority {to}")),
    }
    crate::settings::save(&st.dir, &new)?;
    *s = new;
    Ok(())
}

/// Running programs an agent may stop or prioritize: Windows apps, WSL processes and running containers that use at least
/// `min_mb` of RAM, or 1 % of the CPU or graphics card. Biggest first by `by`. System and DevRes processes are left out.
pub fn list_processes(st: &State, min_mb: u64, by: &str) -> Value {
    let snap = st.last.read().unwrap().clone();
    let min = min_mb.max(1) << 20;
    let mut rows: Vec<(f64, Value)> = Vec::new();
    let mut offers = Vec::new();
    let shown: std::collections::HashSet<String> = crate::winsys::app_exes(&mut st.sys.lock().unwrap()).into_iter().filter(|a| a.window).map(|a| a.name.to_lowercase()).collect();
    let mut gpu: HashMap<String, f64> = HashMap::new();
    for p in snap["windows"]["gpus"].as_array().into_iter().flatten().flat_map(|g| g["procs"].as_array().into_iter().flatten()) {
        let e = gpu.entry(p[0].as_str().unwrap_or("").to_lowercase()).or_default();
        *e = e.max(p[1].as_f64().unwrap_or(0.0));
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    // one row for the model, with the ids of what can be done to it
    let mut add = |mem: u64, cpu: Option<f64>, gpu: f64, mut row: Value, acts: Vec<Value>| {
        if mem < min && cpu.unwrap_or(0.0) < 1.0 && gpu < 1.0 {
            return;
        }
        row["ram_gb"] = json!(gb(mem));
        row["cpu_pct"] = json!(cpu.map(round));
        if gpu > 0.0 {
            row["gpu_pct"] = json!(round(gpu));
        }
        row["idle_days"] = json!(acts.first().and_then(|a| a["idle_secs"].as_i64()).map(|s| s / DAY));
        row["ids"] = acts.iter().map(|a| a["id"].clone()).collect();
        rows.push((match by { "cpu" => cpu.unwrap_or(0.0), "gpu" => gpu, _ => mem as f64 }, row));
        offers.extend(acts.into_iter().map(|mut a| {
            a["cpu"] = json!(cpu.map(round));
            a
        }));
    };
    {
        let db = st.db.lock().unwrap();
        for g in snap["windows"]["groups"].as_array().into_iter().flatten() {
            let name = g["name"].as_str().unwrap_or("");
            let mem = g["mem"].as_u64().unwrap_or(0);
            if crate::winsys::protected_name(name) {
                continue;
            }
            let key = name.to_lowercase();
            let idle = history::idle_secs(&db, "winapp", &key);
            let act = |id: &str, kind: &str, resource: &str, gain: u64, action: Value| {
                let mut a = candidates::item(kind, resource, name.into(), "Windows".into(), gain, idle, action);
                a["id"] = json!(format!("{id}:{key}"));
                a
            };
            let mut acts = Vec::new();
            if shown.contains(&key) {
                acts.push(act("close", "win_close", "ram", mem, json!({ "type": "win_close", "name": name })));
            }
            acts.push(act("force", "win_kill", "ram", mem, json!({ "type": "win_kill", "name": name })));
            let now = priority_of(st, name);
            for to in ["first", "slow", "normal"].into_iter().filter(|to| *to != now) {
                acts.push(act(to, &format!("priority_{to}"), "cpu", 0, json!({ "type": "priority", "name": name, "to": to })));
            }
            let row = json!({ "name": name, "where": "Windows", "processes": g["count"], "window": shown.contains(&key), "cpu_priority": now });
            add(mem, g["cpu"].as_f64(), gpu.get(&key).copied().unwrap_or(0.0), row, acts);
        }
        for d in snap["wsl"]["per_distro"].as_array().into_iter().flatten() {
            let dn = d["name"].as_str().unwrap_or("");
            for g in d["groups"].as_array().into_iter().flatten() {
                let fam = g["name"].as_str().unwrap_or("");
                if fam == "WSL (système)" || fam == "Atlas" || fam == "Système (systemd)" {
                    continue;
                }
                let idle = history::idle_secs(&db, "group", &format!("{dn}/{fam}"));
                for p in g["procs"].as_array().into_iter().flatten() {
                    let pid = p["pid"].as_i64().unwrap_or(0);
                    let mem = p["rss"].as_u64().unwrap_or(0);
                    let act = candidates::item("wsl_proc", "ram", format!("{} ({pid})", p["name"].as_str().unwrap_or("")), format!("{fam} · {dn}"), mem, idle,
                        json!({ "type": "kill", "distro": dn, "pid": pid }));
                    add(mem, p["cpu_pct"].as_f64(), 0.0, json!({ "name": act["label"], "where": act["detail"] }), vec![act]);
                }
            }
        }
        for e in snap["docker"]["engines"].as_array().into_iter().flatten() {
            for c in e["containers"].as_array().into_iter().flatten().filter(|c| c["state"] == "running") {
                let id = c["id"].as_str().unwrap_or("");
                let mem = c["mem"].as_u64().unwrap_or(0);
                let act = candidates::item("container", "ram", c["name"].as_str().unwrap_or("").into(), e["label"].as_str().unwrap_or("").into(), mem,
                    history::idle_secs(&db, "container", id), json!({ "type": "docker", "engine": e["id"], "kind": "container", "id": id, "op": "stop" }));
                add(mem, c["cpu_pct"].as_f64(), 0.0, json!({ "name": c["name"], "where": "Docker container" }), vec![act]);
            }
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    register(st, offers);
    json!({
        "note": "ids: close = like its X button, the app may ask to save; force = killed, unsaved work is lost; first / slow / normal = CPU priority, reversible, \
            closes nothing (slow only applies while the CPU is saturated). idle_days is null when Atlas has not watched it long enough.",
        "items": rows.into_iter().take(50).map(|r| r.1).collect::<Vec<_>>(),
    })
}

/// What was recorded between `from` and `to` minutes ago (7 days at most).
pub fn past(st: &State, from: i64, to: i64) -> R<Value> {
    let to = to.clamp(0, history::SAMPLE_DAYS * 1440 - 1);
    let from = from.clamp(to + 1, history::SAMPLE_DAYS * 1440);
    history::summary(&st.db.lock().unwrap(), (from - to) * 60, history::now() - to * 60).map_err(|e| e.to_string())
}

/// The read tools, by name (ai::tool_defs): the same for the assistant panel and MCP.
pub fn read(st: &State, name: &str, a: &Value) -> R<Value> {
    match name {
        "overview" => Ok(overview(st)),
        "list_cleanups" => Ok(list_cleanups(st)),
        "list_processes" => Ok(list_processes(st, a["min_mb"].as_u64().unwrap_or(150), a["sort_by"].as_str().unwrap_or("ram"))),
        "history" => past(st, a["from_minutes_ago"].as_i64().unwrap_or(60), a["to_minutes_ago"].as_i64().unwrap_or(0)),
        "find_dev_caches" => Ok(find_dev_caches(st, a["min_idle_days"].as_i64().unwrap_or(30), a["distro"].as_str())),
        "find_duplicates" => find_duplicates(st, a["folder"].as_str(), a["min_mb"].as_u64().unwrap_or(10)),
        n => Err(format!("unknown tool {n}")),
    }
}

// ---------- duplicates ----------

/// Folders never searched: apps, tools and repos keep identical files on purpose.
const DUP_SKIP: &[&str] = &["appdata", "node_modules", "$recycle.bin", "windows", "program files", "program files (x86)", "programdata", "system volume information", "onedrive"];

fn hash_file(p: &Path, limit: Option<u64>) -> Option<u64> {
    let f = std::fs::File::open(p).ok()?;
    let mut r: Box<dyn Read> = match limit {
        Some(n) => Box::new(f.take(n)),
        None => Box::new(f),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = r.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        buf[..n].hash(&mut h);
    }
    Some(h.finish())
}

/// Groups of identical files of at least `min` bytes under `root`, largest waste first.
/// Same size → same first 64 KB → same full content (64-bit hash).
pub fn duplicates(root: &Path, min: u64, exclusions: &[String]) -> Vec<Vec<(PathBuf, u64, i64)>> {
    let excl: Vec<String> = exclusions.iter().map(|e| e.trim_end_matches('\\').to_lowercase()).collect();
    let mut by_size: HashMap<u64, Vec<(PathBuf, i64)>> = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let path = e.path();
            let Ok(md) = std::fs::symlink_metadata(&path) else { continue };
            // reparse points (junctions, OneDrive placeholders) and hidden/system files are skipped
            if md.file_attributes() & (0x400 | 0x2 | 0x4) != 0 {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if md.is_dir() {
                if !name.starts_with('.') && !DUP_SKIP.contains(&name.as_str()) && !excl.contains(&path.display().to_string().to_lowercase()) {
                    stack.push(path);
                }
            } else if md.len() >= min {
                let m = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
                by_size.entry(md.len()).or_default().push((path, m));
            }
        }
    }
    let mut groups = Vec::new();
    for (size, files) in by_size.into_iter().filter(|(_, f)| f.len() > 1) {
        let mut by_head: HashMap<u64, Vec<(PathBuf, i64)>> = HashMap::new();
        for (p, m) in files {
            if let Some(h) = hash_file(&p, Some(1 << 16)) {
                by_head.entry(h).or_default().push((p, m));
            }
        }
        for same_head in by_head.into_values().filter(|f| f.len() > 1) {
            let mut by_full: HashMap<u64, Vec<(PathBuf, u64, i64)>> = HashMap::new();
            for (p, m) in same_head {
                let h = if size <= 1 << 16 { hash_file(&p, Some(1 << 16)) } else { hash_file(&p, None) };
                if let Some(h) = h {
                    by_full.entry(h).or_default().push((p, size, m));
                }
            }
            groups.extend(by_full.into_values().filter(|g| g.len() > 1));
        }
    }
    for g in &mut groups {
        g.sort_by_key(|(p, _, m)| (*m, p.display().to_string().len())); // oldest first: the copy kept
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g[0].1 * (g.len() as u64 - 1)));
    groups
}

pub fn find_duplicates(st: &State, root: Option<&str>, min_mb: u64) -> R<Value> {
    let root = match root {
        Some(r) => PathBuf::from(r),
        None => PathBuf::from(std::env::var("USERPROFILE").map_err(|e| e.to_string())?),
    };
    if !root.is_absolute() || !root.is_dir() {
        return Err("root must be an existing absolute Windows folder".into());
    }
    let excl = st.settings.read().unwrap().exclusions.clone();
    let groups = duplicates(&root, min_mb.max(1) << 20, &excl);
    let mut items = Vec::new();
    for g in groups.iter().take(50) {
        let kept = g[0].0.display().to_string();
        for (p, size, m) in &g[1..] {
            let path = p.display().to_string();
            let mut h = std::collections::hash_map::DefaultHasher::new();
            path.to_lowercase().hash(&mut h);
            let mut it = candidates::item("duplicate", "disk", path.clone(), kept.clone(), *size, Some(history::now() - m),
                json!({ "type": "trash", "path": path, "duplicate": true }));
            it["id"] = json!(format!("dup:{:016x}", h.finish()));
            items.push(it);
        }
    }
    let strict = st.settings.read().unwrap().ai.masking != "args";
    let items = register(st, items);
    let wasted: u64 = items.iter().map(|o| o["gain"].as_u64().unwrap_or(0)).sum();
    Ok(json!({
        "root": if strict { Value::Null } else { json!(root) },
        "groups": groups.len(), "wasted_gb": gb(wasted),
        "note": "each item is an extra copy; the oldest copy of each group is kept and never offered",
        "items": items.iter().map(|o| for_model(o, strict)).collect::<Vec<_>>(),
    }))
}

// ---------- actions (shared with the Tauri commands) ----------

pub fn drop_caches(st: &State, level: u8) -> R<()> {
    let d = wsl::list().into_iter().find(|d| d.running && d.version == 2).ok_or("no running WSL2 distro")?;
    st.pool.call(&d.name, json!({ "cmd": "drop_caches", "level": level })).map(|_| ())
}

pub fn docker_action(st: &State, engine: &str, kind: &str, id: &str, op: &str) -> R<String> {
    let e = st.engines.read().unwrap().iter().find(|e| e.id == engine).cloned().ok_or("unknown engine")?;
    let r = docker::action(&e.transport, &st.pool, kind, id, op);
    if kind != "container" || op == "remove" {
        crate::collector::refresh_docker_df(st);
    }
    r
}

pub fn set_sparse(st: &State, distro: &str, on: bool) -> R<String> {
    if wsl::list().iter().any(|d| d.name == distro && d.running) {
        st.pool.retain(&[]);
        wsl::terminate(distro)?;
    }
    wsl::set_sparse(distro, on)
}

pub fn fstrim(st: &State, distro: &str) -> R<String> {
    wsl::validate(distro)?;
    let v = st.pool.call(distro, json!({ "cmd": "fstrim" }))?;
    Ok(v["output"].as_str().unwrap_or("").to_string())
}

pub fn compact(st: &State, path: &str) -> R<Value> {
    let v = wsl::vhdx_list().into_iter().find(|v| v.path.eq_ignore_ascii_case(path)).ok_or("unknown virtual disk")?;
    st.pool.retain(&[]);
    wsl::shutdown()?;
    std::thread::sleep(std::time::Duration::from_secs(3));
    let out = elevated::compact(&v.path)?;
    let after = wsl::allocated_size(Path::new(&v.path)).unwrap_or(0);
    Ok(json!({ "before": v.allocated, "after": after, "output": out }))
}

pub fn systemctl(st: &State, distro: &str, unit: &str, action: &str) -> R<String> {
    let v = st.pool.call(distro, json!({ "cmd": "systemctl", "unit": unit, "action": action }))?;
    Ok(v["output"].as_str().unwrap_or("").to_string())
}

pub fn kill_windows(st: &State, name: &str, pid: Option<u32>) -> R<u32> {
    crate::winsys::kill(&mut st.sys.lock().unwrap(), name, pid)
}

pub fn kill_wsl(st: &State, distro: &str, pid: i64, force: bool) -> R<()> {
    st.pool.call(distro, json!({ "cmd": "kill", "pid": pid, "force": force })).map(|_| ())
}

pub fn clean_path(st: &State, distro: &str, path: &str) -> R<u64> {
    let v = st.pool.call(distro, json!({ "cmd": "clean", "path": path }))?;
    // drop it from the cached cache list
    let db = st.db.lock().unwrap();
    let key = format!("caches:{distro}");
    if let Some((_, list)) = history::get_scan(&db, &key) {
        let kept: Vec<Value> = list.as_array().cloned().unwrap_or_default().into_iter().filter(|c| c["path"] != path).collect();
        let _ = history::save_scan(&db, &key, &Value::Array(kept));
    }
    Ok(v["freed"].as_u64().unwrap_or(0))
}

/// System folders, drive roots, the profile itself and virtual disks are never deleted.
pub fn protected(p: &Path) -> bool {
    let s = p.display().to_string().to_lowercase();
    p.parent().is_none()
        || p.components().count() <= 3
        || std::env::var("USERPROFILE").is_ok_and(|h| s.trim_end_matches('\\') == h.to_lowercase())
        || ["\\windows", "\\program files", "\\programdata", "\\$recycle.bin", "\\system volume information"]
            .iter()
            .any(|x| s.get(2..).is_some_and(|rest| rest.starts_with(x)))
        || s.ends_with(".vhdx")
}

pub fn trash_path(path: &str) -> R<()> {
    let p = Path::new(path);
    if !p.is_absolute() || !p.exists() || protected(p) {
        return Err("refused: protected or missing path".into());
    }
    trash::delete(p).map_err(|e| e.to_string())
}

/// Runs one action. Returns the bytes measured as freed when the action can tell.
pub fn exec(st: &State, a: &Value) -> R<Option<u64>> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    match a["type"].as_str().unwrap_or("") {
        "drop_caches" => drop_caches(st, 3).map(|_| None),
        "docker" => docker_action(st, &s("engine"), &s("kind"), &s("id"), &s("op")).map(|_| None),
        "systemctl" => systemctl(st, &s("distro"), &s("unit"), &s("action")).map(|_| None),
        "sparse" => set_sparse(st, &s("distro"), true).map(|_| None),
        "fstrim" => fstrim(st, &s("distro")).map(|_| None),
        "compact" => compact(st, &s("path")).map(|v| Some(v["before"].as_u64().unwrap_or(0).saturating_sub(v["after"].as_u64().unwrap_or(0)))),
        "clean" => clean_path(st, &s("distro"), &s("path")).map(Some),
        "trash" => trash_path(&s("path")).map(|_| None),
        "win_close" => crate::winsys::close(&s("name")).map(|_| None),
        "priority" => set_priority(st, &s("name"), &s("to")).map(|_| None),
        "win_kill" => kill_windows(st, &s("name"), None).map(|_| None),
        "kill" => kill_wsl(st, &s("distro"), a["pid"].as_i64().unwrap_or(0), false).map(|_| None),
        "uninstall" => Err("uninstalling a program is only possible from the Atlas window".into()),
        t => Err(format!("unknown action {t}")),
    }
}

/// Runs offers by id. `allow` decides per offer (policy of the caller); every run is logged with its source.
pub fn run_offers(st: &State, ids: &[String], source: &str, allow: impl Fn(&Value) -> R<()>) -> Vec<Value> {
    let out = ids
        .iter()
        .map(|id| {
            let Some(o) = offer(st, id) else {
                return json!({ "id": id, "ok": false, "error": "unknown or expired suggestion: list it again" });
            };
            if let Err(e) = allow(&o) {
                return json!({ "id": id, "label": o["label"], "ok": false, "error": e });
            }
            let undo = (o["action"]["type"] == "priority").then(|| priority_of(st, o["action"]["name"].as_str().unwrap_or("")));
            match exec(st, &o["action"]) {
                Ok(freed) => {
                    let gain = freed.unwrap_or(o["gain"].as_u64().unwrap_or(0));
                    let _ = history::add_cleanup(&st.db.lock().unwrap(), o["kind"].as_str().unwrap_or(""), o["label"].as_str().unwrap_or(""), gain, source);
                    st.offers.lock().unwrap().remove(id);
                    json!({ "id": id, "label": o["label"], "ok": true, "estimated": o["gain"], "measured": freed, "undo": undo })
                }
                Err(e) => json!({ "id": id, "label": o["label"], "ok": false, "error": e }),
            }
        })
        .collect();
    st.wake();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(autonomy: &str) -> Ai {
        Ai { autonomy: autonomy.into(), ..Ai::default() }
    }

    #[test]
    fn policy_follows_autonomy_and_sensitive_switches() {
        let cache = json!({ "type": "clean" });
        let stop = json!({ "type": "docker", "kind": "container", "op": "stop" });
        let volume = json!({ "type": "docker", "kind": "volume", "op": "remove" });
        assert!(needs_confirm(&cfg("ask"), &cache));
        assert!(!needs_confirm(&cfg("safe"), &cache));
        assert!(needs_confirm(&cfg("safe"), &stop));
        assert!(!needs_confirm(&cfg("all"), &stop));
        assert!(needs_confirm(&cfg("all"), &volume));
        let mut c = cfg("all");
        c.confirm.insert("docker_volume".into(), false);
        assert!(!needs_confirm(&c, &volume));
        assert!(matches!(mcp_policy(&c, &json!({ "type": "compact" })), McpPolicy::Forbid(_)));
        assert!(matches!(mcp_policy(&cfg("ask"), &volume), McpPolicy::Elicit));
        assert!(matches!(mcp_policy(&cfg("ask"), &stop), McpPolicy::Allow));
        let close = json!({ "type": "win_close", "name": "chrome" });
        assert!(needs_confirm(&cfg("safe"), &close));
        assert!(!needs_confirm(&cfg("all"), &close));
        let kill = json!({ "type": "win_kill", "name": "chrome" });
        assert!(needs_confirm(&cfg("all"), &kill)); // unsaved work is lost: always asks
        assert!([close, kill].iter().all(|a| matches!(mcp_policy(&cfg("all"), a), McpPolicy::Elicit)));
        let slow = json!({ "type": "priority", "name": "chrome", "to": "slow" });
        assert!(needs_confirm(&cfg("ask"), &slow));
        assert!(!needs_confirm(&cfg("safe"), &slow)); // reversible
        assert!(matches!(mcp_policy(&cfg("ask"), &slow), McpPolicy::Allow));
    }

    #[test]
    fn processes_offer_priorities_and_undo() {
        let dir = std::env::temp_dir().join(format!("devres-ai-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let st = State::new(dir.clone());
        *st.last.write().unwrap() = json!({
            "windows": { "groups": [
                { "name": "Big", "count": 3, "mem": 900u64 << 20, "cpu": 0.1 },
                { "name": "Busy", "count": 1, "mem": 5u64 << 20, "cpu": 30.0 },
                { "name": "Quiet", "count": 1, "mem": 5u64 << 20, "cpu": 0.0 },
                { "name": "svchost", "count": 9, "mem": 900u64 << 20, "cpu": 9.0 },
            ], "gpus": [{ "procs": [["big", 12.0, 0, "3D"]] }] },
        });
        let names = |by: &str| list_processes(&st, 150, by)["items"].as_array().unwrap().iter().map(|i| i["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names("ram"), ["Big", "Busy"]); // small but busy counts, system and quiet do not
        assert_eq!(names("cpu"), ["Busy", "Big"]);
        assert_eq!(names("gpu"), ["Big", "Busy"]);
        assert!(offer(&st, "first:svchost").is_none());
        let r = run_offers(&st, &["slow:busy".into()], "ai", |_| Ok(()));
        assert_eq!((&r[0]["ok"], &r[0]["undo"]), (&json!(true), &json!("normal")));
        assert_eq!(crate::settings::load(&dir).cpu.slow, ["busy"]); // saved, not only in memory
        names("cpu");
        let r = run_offers(&st, &["first:busy".into()], "ai", |_| Ok(()));
        assert_eq!(r[0]["undo"], "slow");
        let s = st.settings.read().unwrap().clone();
        assert_eq!((s.cpu.protect, s.cpu.slow), (vec!["busy".to_string()], vec![])); // in one list at most
        assert!(set_priority(&st, "svchost", "slow").is_err());
        drop(st);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn finds_duplicates_and_keeps_oldest() {
        let dir = std::env::temp_dir().join(format!("devres-dup-{}", std::process::id()));
        let sub = dir.join("b");
        std::fs::create_dir_all(&sub).unwrap();
        let data = vec![7u8; 200_000];
        std::fs::write(dir.join("a.bin"), &data).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        std::fs::write(sub.join("a copy.bin"), &data).unwrap();
        let mut other = data.clone();
        other[150_000] = 1; // same size and head, different content
        std::fs::write(sub.join("other.bin"), &other).unwrap();
        let g = duplicates(&dir, 1000, &[]);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].len(), 2);
        assert!(g[0][0].0.ends_with("a.bin"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn protects_system_paths() {
        assert!(protected(Path::new("C:\\")));
        assert!(protected(Path::new("C:\\Users")));
        assert!(protected(Path::new("C:\\Windows\\Temp\\x")));
        assert!(protected(Path::new("D:\\vm\\disk.vhdx")));
        assert!(!protected(Path::new("C:\\Users\\me\\Downloads\\big.iso")));
    }
}
