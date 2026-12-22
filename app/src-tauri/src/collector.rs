//! Shared state and the collection loop (snapshot → UI event, history, alerts, scheduled scans).

use crate::agent::{self, Pool};
use crate::docker::{self, Engine};
use crate::history::{self, Sample};
use crate::settings::Settings;
use crate::util::mask_cmd;
use crate::{cpu, winsys, wsl};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

pub struct State {
    pub dir: PathBuf,
    pub settings: RwLock<Settings>,
    pub pool: Pool,
    pub db: Mutex<Connection>,
    pub pdh: Mutex<Option<winsys::Pdh>>,
    pub sys: Mutex<sysinfo::System>,
    pub last: RwLock<Value>,
    pub engines: RwLock<Vec<Engine>>,
    pub docker_df: RwLock<HashMap<String, (i64, Value)>>,
    pub visible: AtomicBool,
    rates: Mutex<cpu::Rates>,
    hogs: Mutex<cpu::Watch>,
    pub priority: Mutex<crate::priority::Priority>,
    pub rules: Mutex<crate::rules::Watch>,
    /// active usage profile and what it stopped (saved in the database)
    pub profile: Mutex<crate::profiles::Saved>,
    /// profile chosen in the tray, waiting for the window to show its preview
    pub pending_profile: Mutex<Option<String>>,
    /// page of the clicked notification, waiting for the window to load
    pub pending_page: Mutex<Option<String>>,
    /// profile id → why its shortcut could not be registered
    pub shortcut_errors: Mutex<HashMap<String, String>>,
    pub scanning: Mutex<HashSet<String>>,
    /// actions DevRes found and an agent may name by id (tools.rs)
    pub offers: Mutex<HashMap<String, Value>>,
    /// assistant panel conversation (ai.rs)
    pub chat: Mutex<crate::ai::Chat>,
    alerted: Mutex<HashMap<String, i64>>,
    wake: (Mutex<bool>, Condvar),
}

impl State {
    pub fn new(dir: PathBuf) -> State {
        let settings = crate::settings::load(&dir);
        let db = history::open(&dir).expect("open database");
        let profile = Mutex::new(crate::profiles::load(&db));
        State {
            dir,
            settings: RwLock::new(settings),
            pool: Pool::default(),
            db: Mutex::new(db),
            pdh: Mutex::new(winsys::Pdh::new()),
            sys: Mutex::new(sysinfo::System::new()),
            last: RwLock::new(Value::Null),
            engines: RwLock::new(vec![]),
            docker_df: RwLock::new(HashMap::new()),
            visible: AtomicBool::new(true),
            rates: Mutex::default(),
            hogs: Mutex::default(),
            priority: Mutex::default(),
            rules: Mutex::default(),
            profile,
            pending_profile: Mutex::default(),
            pending_page: Mutex::default(),
            shortcut_errors: Mutex::default(),
            scanning: Mutex::new(HashSet::new()),
            offers: Mutex::new(HashMap::new()),
            chat: Mutex::new(crate::ai::Chat::default()),
            alerted: Mutex::new(HashMap::new()),
            wake: (Mutex::new(false), Condvar::new()),
        }
    }

    /// Ask the loop for an immediate refresh (after an action, or when the window shows up).
    pub fn wake(&self) {
        *self.wake.0.lock().unwrap() = true;
        self.wake.1.notify_all();
    }

    fn sleep(&self, d: Duration) {
        let g = self.wake.0.lock().unwrap();
        let (mut g, _) = self.wake.1.wait_timeout_while(g, d, |w| !*w).unwrap();
        *g = false;
    }
}

// ---------- Linux process families ----------

fn family(name: &str, cmd: &str) -> String {
    let c = cmd.to_lowercase();
    if c.contains("vscode-server") || c.contains(".vscode") {
        return "VS Code Server".into();
    }
    if c.contains("claude") {
        return "Claude Code".into();
    }
    match name {
        n if n.starts_with("Relay(") || n == "init" || n.starts_with("init-") || n == "SessionLeader" || n == "plan9" || n == "login" || n == "(sd-pam)" || n == "agetty" => "WSL (système)".into(),
        n if n.starts_with(".devres-agent") => "Atlas".into(),
        n if n.starts_with("containerd") || n == "dockerd" || n == "docker-proxy" || n == "runc" => "Docker".into(),
        "node" | "npm" | "npx" | "pnpm" | "bun" | "deno" => "Node.js".into(),
        n if n.starts_with("python") || n == "uvicorn" || n == "gunicorn" => "Python".into(),
        n if n.starts_with("postgres") => "PostgreSQL".into(),
        n if n.starts_with("redis") => "Redis".into(),
        "java" => "Java".into(),
        n if n.starts_with("systemd") || n == "init" || n == "dbus-daemon" => "Système (systemd)".into(),
        n if n.starts_with("rust-analyzer") || n == "cargo" || n == "rustc" => "Rust".into(),
        n if n.ends_with("sh") && n.len() <= 4 => "Shells".into(),
        n => n.to_string(),
    }
}

/// `cpu` = CPU seconds since each process started; `cpu_pct` = % of the PC now (null until the second read).
fn group_procs(snap: &Value, clk: f64, distro: &str, rates: &mut cpu::Rates) -> Vec<Value> {
    let (now, threads) = (Instant::now(), cpu::threads());
    let mut m: HashMap<String, (u64, f64, Option<f64>, Vec<Value>)> = HashMap::new();
    for p in snap["procs"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or("");
        let cmd = p["cmd"].as_str().unwrap_or("");
        let e = m.entry(family(name, cmd)).or_default();
        e.0 += p["rss"].as_u64().unwrap_or(0);
        let secs = p["cpu_ticks"].as_f64().unwrap_or(0.0) / clk;
        e.1 += secs;
        // the start time tells a reused pid apart
        let pct = rates.cores(format!("{distro}/{}/{}", p["pid"], p["start_ticks"]), secs, now).map(|c| c / threads * 100.0);
        if let Some(x) = pct {
            *e.2.get_or_insert(0.0) += x;
        }
        e.3.push(json!({
            "pid": p["pid"], "name": name, "cmd": mask_cmd(cmd), "rss": p["rss"],
            "cpu": secs, "cpu_pct": pct,
        }));
    }
    let mut v: Vec<Value> = m
        .into_iter()
        .map(|(name, (rss, cpu, pct, mut procs))| {
            procs.sort_by_key(|p| std::cmp::Reverse(p["rss"].as_u64().unwrap_or(0)));
            let count = procs.len();
            procs.truncate(15);
            json!({ "name": name, "count": count, "rss": rss, "cpu": cpu, "cpu_pct": pct, "procs": procs })
        })
        .collect();
    v.sort_by_key(|g| std::cmp::Reverse(g["rss"].as_u64().unwrap_or(0)));
    v
}

// ---------- snapshot ----------

fn agent_snapshot(st: &State, distro: &str) -> Result<Value, String> {
    let req = json!({ "cmd": "snapshot" });
    if st.visible.load(Ordering::Relaxed) {
        st.pool.call(distro, req)
    } else {
        // in background, don't hold a process in the distro: it would keep WSL from going idle
        agent::oneshot(distro, req)
    }
}

pub fn collect(st: &State, tick: u64) -> Value {
    let s = st.settings.read().unwrap().clone();
    let mut out = json!({ "ts": history::now(), "modules": s.modules.clone() });

    if s.modules.ram_windows {
        let (mem, all_procs, private, temp, gpus, io) = {
            let pdh = st.pdh.lock().unwrap();
            let mem = winsys::memory(pdh.as_ref()); // reads the counters of the two others
            (mem, pdh.as_ref().map(|p| p.processes()).unwrap_or_default(), pdh.as_ref().map(|p| p.private()).unwrap_or_default(), pdh.as_ref().and_then(|p| p.temperature()), pdh.as_ref().and_then(|p| crate::gpu::read(p, st.visible.load(Ordering::Relaxed))), pdh.as_ref().map(|p| p.io()))
        };
        let mut sys = st.sys.lock().unwrap();
        let mut groups = winsys::process_groups(&mut sys);
        winsys::fill_protected(&mut groups, all_procs, &private);
        let apps: Vec<(String, f64, u64)> = winsys::background(&sys, &groups)
            .into_iter()
            .filter(|g| !s.cpu.hog_ignored.contains(&g.name.to_lowercase()))
            .map(|g| (g.name.clone(), g.cpu as f64, g.mem))
            .collect();
        let hogs = st.hogs.lock().unwrap().update(&apps, s.cpu.hog_pct, s.cpu.hog_minutes as i64 * 60, history::now());
        out["windows"] = json!({ "mem": mem, "cpu": winsys::cpu(&mut sys), "groups": groups, "gpus": gpus, "io": io, "hogs": hogs, "priority": st.priority.lock().unwrap().status() });
        if out["windows"]["cpu"].is_object() {
            out["windows"]["cpu"]["temp"] = json!(temp);
        }
    }

    let distros = wsl::list();
    let running: Vec<String> = distros.iter().filter(|d| d.running && d.version == 2).map(|d| d.name.clone()).collect();
    st.pool.retain(&running);

    let mut wsl_out = json!({ "installed": !distros.is_empty() || wsl::installed(), "distros": distros, "per_distro": [] });
    let mut sock_distros = Vec::new();
    if s.modules.ram_wsl || s.modules.storage || s.modules.docker {
        let snaps: Vec<(String, Result<Value, String>)> = std::thread::scope(|sc| {
            let hs: Vec<_> = running.iter().map(|d| (d.clone(), sc.spawn(|| agent_snapshot(st, d)))).collect();
            hs.into_iter().map(|(d, h)| (d, h.join().unwrap_or(Err("panic".into())))).collect()
        });
        let mut per = Vec::new();
        for (d, r) in snaps {
            match r {
                Ok(v) => {
                    if v["docker_sock"].as_bool() == Some(true) && d != "docker-desktop" {
                        sock_distros.push(d.clone());
                    }
                    if wsl_out.get("vm").is_none() {
                        let m = &v["mem"];
                        let g = |k: &str| m[k].as_u64().unwrap_or(0);
                        let cache = (g("cached") + g("buffers") + g("slab_reclaimable")).saturating_sub(g("shmem"));
                        let real = g("total").saturating_sub(g("free")).saturating_sub(cache);
                        wsl_out["vm"] = json!({
                            "total": g("total"), "free": g("free"), "available": g("available"),
                            "cache": cache, "real": real, "slab": g("slab"),
                            "swap_total": g("swap_total"), "swap_used": g("swap_total").saturating_sub(g("swap_free")),
                        });
                    }
                    let clk = v["clk_tck"].as_f64().unwrap_or(100.0).max(1.0);
                    let mut services: Vec<Value> = v["services"].as_array().cloned().unwrap_or_default();
                    services.sort_by_key(|x| std::cmp::Reverse(x["mem"].as_u64().unwrap_or(0)));
                    per.push(json!({
                        "name": d, "ok": true, "groups": group_procs(&v, clk, &d, &mut st.rates.lock().unwrap()), "services": services,
                        "df": v["root_df"], "docker_sock": v["docker_sock"], "uptime": v["uptime"],
                    }));
                }
                Err(e) => per.push(json!({ "name": d, "ok": false, "error": e })),
            }
        }
        wsl_out["per_distro"] = Value::Array(per);
    }
    out["wsl"] = wsl_out;

    if s.modules.docker {
        if tick % 15 == 0 || st.engines.read().unwrap().is_empty() && tick % 5 == 0 {
            *st.engines.write().unwrap() = docker::detect(&st.pool, &sock_distros);
        }
        let engines = st.engines.read().unwrap().clone();
        let mut list = Vec::new();
        for e in &engines {
            let mut cs = docker::containers(&e.transport, &st.pool);
            let (mut rates, now) = (st.rates.lock().unwrap(), Instant::now());
            for c in cs.iter_mut().flatten().filter(|c| c.state == "running") {
                c.cpu_pct = rates.cores(format!("c/{}", c.id), c.cpu_ns as f64 / 1e9, now).map(|x| x / cpu::threads() * 100.0);
            }
            let df = st.docker_df.read().unwrap().get(&e.id).cloned();
            list.push(json!({
                "id": e.id, "label": e.label, "transport": e.transport,
                "containers": cs.as_ref().ok(), "error": cs.as_ref().err(),
                "df": df.as_ref().map(|d| &d.1), "df_ts": df.as_ref().map(|d| d.0),
            }));
        }
        out["docker"] = json!({ "engines": list });
    }
    // last: reading a Docker installed inside a distro opens its agent again, and it would keep WSL from going idle
    if !st.visible.load(Ordering::Relaxed) {
        st.pool.retain(&[]);
    }

    st.rates.lock().unwrap().turn();

    if s.modules.storage {
        let vols = winsys::volumes();
        let mut vhdx = wsl::vhdx_list();
        let mut inside: HashMap<String, u64> = HashMap::new();
        for d in out["wsl"]["per_distro"].as_array().into_iter().flatten() {
            if let Some(u) = d["df"]["used"].as_u64() {
                inside.insert(d["name"].as_str().unwrap_or("").to_string(), u);
            }
        }
        let vhdx_json: Vec<Value> = vhdx
            .drain(..)
            .map(|v| {
                let mut used = inside.get(&v.owner).copied();
                if used.is_none() && v.owner == "docker-desktop-data" {
                    // estimate from Docker Desktop's df: images + volumes + build cache
                    let desktop = st.engines.read().unwrap().iter().find(|e| matches!(e.transport, docker::Transport::Pipe(_))).map(|e| e.id.clone());
                    used = desktop.and_then(|id| st.docker_df.read().unwrap().get(&id).map(|(_, df)| docker_df_total(df)));
                }
                let reclaimable = used.map(|u| v.allocated.saturating_sub(u));
                json!({ "owner": v.owner, "path": v.path, "allocated": v.allocated, "logical": v.logical, "sparse": v.sparse, "used": used, "reclaimable": reclaimable })
            })
            .collect();
        let scans: HashMap<String, i64> = history::scans_ts(&st.db.lock().unwrap()).into_iter().collect();
        out["storage"] = json!({ "volumes": vols, "vhdx": vhdx_json, "scans": scans });
    }
    out
}

pub fn docker_df_total(df: &Value) -> u64 {
    let sum = |k: &str, f: &str| df[k].as_array().map(|a| a.iter().map(|x| x[f].as_u64().unwrap_or(0)).sum::<u64>()).unwrap_or(0);
    df["layers_size"].as_u64().unwrap_or(0) + sum("volumes", "size") + sum("build_cache", "size") + sum("containers", "size_rw")
}

pub fn refresh_docker_df(st: &State) {
    let engines = st.engines.read().unwrap().clone();
    for e in engines {
        if let Ok(df) = docker::disk_usage(&e.transport, &st.pool) {
            st.docker_df.write().unwrap().insert(e.id.clone(), (history::now(), df));
        }
    }
}

// ---------- history + activity ----------

/// Smaller apps are merged in the memory map (SMALL in Memory.tsx).
const SMALL: u64 = 20 << 20;

/// What a past moment shows (map, process list, CPU chart): the biggest programs by RAM, the busiest by CPU, and the
/// others together. Format: history::add_proc_sample.
fn top_procs(snap: &Value) -> Value {
    type Item = (String, String, u64, Option<f64>, Vec<u64>);
    let mut v: Vec<Item> = Vec::new();
    let mut add = |src: String, x: &Value, mem: &str, cpu: &str| {
        v.push((src, x["name"].as_str().unwrap_or("").into(), x[mem].as_u64().unwrap_or(0), x[cpu].as_f64(), {
            let procs = x["procs"].as_array().map(Vec::as_slice).unwrap_or_default();
            // one process = the app itself, nothing to split
            procs.iter().filter(|_| procs.len() > 1).filter_map(|p| p[mem].as_u64()).filter(|b| *b >= SMALL).map(|b| b >> 20).collect()
        }));
    };
    for g in snap["windows"]["groups"].as_array().into_iter().flatten() {
        add("w".into(), g, "mem", "cpu");
    }
    let mut containers = false;
    for e in snap["docker"]["engines"].as_array().into_iter().flatten() {
        for c in e["containers"].as_array().into_iter().flatten().filter(|c| c["state"] == "running") {
            containers = true;
            add(format!("c:{}", e["label"].as_str().unwrap_or("")), c, "mem", "cpu_pct");
        }
    }
    for d in snap["wsl"]["per_distro"].as_array().into_iter().flatten() {
        let dn = d["name"].as_str().unwrap_or("");
        if containers && dn == "docker-desktop" {
            continue; // its processes are the containers above
        }
        for g in d["groups"].as_array().into_iter().flatten() {
            add(format!("l:{dn}"), g, "rss", "cpu_pct");
        }
    }
    v.sort_by(|a, b| b.3.unwrap_or(0.0).total_cmp(&a.3.unwrap_or(0.0)));
    // all those the CPU chart can name (chart_pct starts at 1 %)
    let busy = v.iter().enumerate().take_while(|(i, p)| p.3.unwrap_or(0.0) >= if *i < 10 { 0.1 } else { 1.0 }).count();
    let mut keep: Vec<_> = v.drain(..busy).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.2));
    let big = v.iter().take_while(|p| p.2 >= SMALL).count().max(25).min(v.len());
    let small = v.split_off(big);
    keep.extend(v);
    let mut rest: std::collections::BTreeMap<String, (u64, f64)> = Default::default();
    for p in small {
        let r = rest.entry(p.0).or_default();
        *r = (r.0 + p.2, r.1 + p.3.unwrap_or(0.0));
    }
    keep.extend(rest.into_iter().map(|(src, (mem, cpu))| (src, "…".to_string(), mem, Some(cpu), vec![])));
    keep.sort_by_key(|p| std::cmp::Reverse(p.2));
    let round = |c: f64| (c * 10.0).round() / 10.0;
    let mut out: Vec<Value> = keep.into_iter().map(|(s, n, m, c, parts)| {
        let mut p = json!([s, n, m, c.map(round)]);
        if !parts.is_empty() {
            p.as_array_mut().unwrap().push(json!(parts));
        }
        p
    }).collect();
    if let Some(b) = snap["windows"]["mem"]["kernel"].as_u64() {
        out.push(json!(["s", "kernel", b, null]));
    }
    if let Some(b) = snap["wsl"]["vm"]["cache"].as_u64() {
        out.push(json!(["k", "", b, null]));
    }
    let all = &snap["windows"]["cpu"];
    if let (Some(t), Some(cores)) = (all["total"].as_f64(), all["cores"].as_array()) {
        out.push(json!(["t", "", all["temp"].as_f64().unwrap_or(0.0).round() as u64, round(t), cores.iter().map(|c| c.as_f64().unwrap_or(0.0).round() as u64).collect::<Vec<_>>()]));
    }
    json!(out)
}

/// Memory sample every call; per-entity activity only when `activity` (every 30 s, it writes one row per app).
fn record(st: &State, snap: &Value, activity: bool) {
    let exes = if activity && st.settings.read().unwrap().modules.programs { winsys::exe_paths(&mut st.sys.lock().unwrap()) } else { vec![] };
    let db = st.db.lock().unwrap();
    let _ = history::touch_exes(&db, &exes);
    let w = &snap["windows"]["mem"];
    let vm = &snap["wsl"]["vm"];
    let mut docker_mem = 0;
    for e in snap["docker"]["engines"].as_array().into_iter().flatten() {
        for c in e["containers"].as_array().into_iter().flatten() {
            docker_mem += c["mem"].as_u64().unwrap_or(0);
            if activity && c["state"] == "running" {
                let _ = history::touch(&db, "container", c["id"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or(""),
                    c["cpu_ns"].as_f64().unwrap_or(0.0) / 1e9, 2.0, false);
            }
        }
    }
    let _ = history::add_sample(&db, &Sample {
        win_used: w["used"].as_u64().unwrap_or(0),
        win_total: w["total"].as_u64().unwrap_or(0),
        standby: w["standby"].as_u64().unwrap_or(0),
        compressed: w["compressed"].as_u64().unwrap_or(0),
        wsl_real: vm["real"].as_u64().unwrap_or(0),
        wsl_cache: vm["cache"].as_u64().unwrap_or(0),
        docker_mem,
        cpu: snap["windows"]["cpu"]["total"].as_f64(),
    });
    if !activity {
        return;
    }
    for g in snap["windows"]["groups"].as_array().into_iter().flatten() {
        let n = g["name"].as_str().unwrap_or("");
        let _ = history::touch(&db, "winapp", &n.to_lowercase(), n, g["cpu_total"].as_f64().unwrap_or(0.0), 2.0, false);
    }
    for d in snap["wsl"]["distros"].as_array().into_iter().flatten() {
        let name = d["name"].as_str().unwrap_or("");
        let _ = history::touch(&db, "distro", name, name, 0.0, 0.0, d["running"] == true);
    }
    for d in snap["wsl"]["per_distro"].as_array().into_iter().flatten() {
        let dn = d["name"].as_str().unwrap_or("");
        for s in d["services"].as_array().into_iter().flatten() {
            let n = s["name"].as_str().unwrap_or("");
            let _ = history::touch(&db, "service", &format!("{dn}/{n}"), n, s["cpu_usec"].as_f64().unwrap_or(0.0) / 1e6, 2.0, false);
        }
        for g in d["groups"].as_array().into_iter().flatten() {
            let n = g["name"].as_str().unwrap_or("");
            let _ = history::touch(&db, "group", &format!("{dn}/{n}"), n, g["cpu"].as_f64().unwrap_or(0.0), 2.0, false);
        }
    }
}

// ---------- alerts ----------

fn alerts(app: &AppHandle, st: &State, snap: &Value) {
    let s = st.settings.read().unwrap().clone();
    if !s.alerts.enabled {
        return;
    }
    let fr = s.language != "en";
    let gb = |b: u64| b as f64 / 1_073_741_824.0;
    // key, title, text, page opened by a click
    let mut fire: Vec<(String, String, String, &str)> = Vec::new();
    let vm = &snap["wsl"]["vm"];
    if let (Some(total), Some(free), Some(cache)) = (vm["total"].as_u64(), vm["free"].as_u64(), vm["cache"].as_u64()) {
        let used = total - free;
        if gb(used) > s.alerts.wsl_total_gb && gb(cache) > s.alerts.wsl_cache_gb {
            fire.push(("wsl".into(), if fr { "WSL garde beaucoup de mémoire" } else { "WSL is holding a lot of memory" }.into(), if fr {
                format!("WSL utilise {:.1} Go dont {:.1} Go de cache récupérable", gb(used), gb(cache))
            } else {
                format!("WSL uses {:.1} GB, {:.1} GB of it reclaimable cache", gb(used), gb(cache))
            }, "memory"));
        }
    }
    for v in snap["storage"]["volumes"].as_array().into_iter().flatten() {
        let (total, free) = (v["total"].as_u64().unwrap_or(0), v["free"].as_u64().unwrap_or(0));
        if total > 0 && (free as f64 / total as f64) * 100.0 < s.alerts.disk_free_pct {
            let m = v["mount"].as_str().unwrap_or("").trim_end_matches('\\');
            fire.push((format!("vol:{m}"), if fr { format!("Disque {m} presque plein") } else { format!("Disk {m} almost full") }, if fr {
                format!("Plus que {:.0} Go libres sur {:.0} Go", gb(free), gb(total))
            } else {
                format!("Only {:.0} GB free out of {:.0} GB", gb(free), gb(total))
            }, "storage"));
        }
    }
    for v in snap["storage"]["vhdx"].as_array().into_iter().flatten() {
        if let Some(r) = v["reclaimable"].as_u64() {
            if gb(r) > s.alerts.vhdx_bloat_gb {
                let o = v["owner"].as_str().unwrap_or("");
                fire.push((format!("vhdx:{o}"), if fr { "Espace disque à récupérer" } else { "Disk space to get back" }.into(), if fr {
                    format!("Le disque virtuel de {o} peut rendre {:.0} Go à Windows", gb(r))
                } else {
                    format!("{o}'s virtual disk could give {:.0} GB back to Windows", gb(r))
                }, "candidates"));
            }
        }
    }
    let now = history::now();
    let mut done = st.alerted.lock().unwrap();
    for (key, title, body, page) in fire {
        if done.get(&key).is_some_and(|t| now - t < 6 * 3600) {
            continue;
        }
        done.insert(key, now);
        crate::notify::show(app, &title, &body, page.into());
    }
}

// ---------- scheduled scans ----------

fn scheduled_scans(app: &AppHandle, st: &State) {
    let s = st.settings.read().unwrap().clone();
    let done: HashMap<String, i64> = history::scans_ts(&st.db.lock().unwrap()).into_iter().collect();
    for (target, mode) in &s.scan_modes {
        if mode != "scheduled" {
            continue;
        }
        let key = format!("scan:{target}");
        if done.get(&key).is_some_and(|t| history::now() - t < s.scan_every_hours as i64 * 3600) {
            continue;
        }
        crate::commands::start_scan(app.clone(), target.clone());
    }
}

pub fn run(app: AppHandle) {
    std::thread::spawn(move || {
        let st = app.state::<State>();
        let mut tick: u64 = 0;
        let mut last_record = Instant::now() - Duration::from_secs(3600);
        let mut last_sample = Instant::now() - Duration::from_secs(3600);
        let mut last_procs = Instant::now() - Duration::from_secs(3600);
        let mut last_df = Instant::now() - Duration::from_secs(3600);
        let mut last_maint = Instant::now() - Duration::from_secs(3600);
        loop {
            let s = st.settings.read().unwrap().clone();
            let visible = st.visible.load(Ordering::Relaxed);
            if !visible && !s.background {
                st.pool.retain(&[]);
                st.sleep(Duration::from_secs(5));
                continue;
            }
            let snap = collect(&st, tick);
            *st.last.write().unwrap() = snap.clone();
            let _ = app.emit("snapshot", &snap);
            crate::rules::check(&app, &st, &snap);
            let activity = last_record.elapsed() >= Duration::from_secs(30);
            if activity || last_sample.elapsed() >= Duration::from_secs(5) {
                record(&st, &snap, activity);
                last_sample = Instant::now();
            }
            if last_procs.elapsed() >= Duration::from_secs(s.proc_history_secs.clamp(5, 60)) {
                last_procs = Instant::now();
                let _ = history::add_proc_sample(&st.db.lock().unwrap(), &top_procs(&snap));
                if let Ok(g) = serde_json::from_value::<Vec<crate::gpu::Gpu>>(snap["windows"]["gpus"].clone()) {
                    let _ = history::add_gpu_sample(&st.db.lock().unwrap(), &json!(crate::gpu::compact(&g)));
                }
            }
            if activity {
                alerts(&app, &st, &snap);
                last_record = Instant::now();
            }
            if s.modules.docker && last_df.elapsed() >= Duration::from_secs(120) {
                last_df = Instant::now();
                let a = app.clone();
                std::thread::spawn(move || refresh_docker_df(&a.state::<State>()));
            }
            if last_maint.elapsed() >= Duration::from_secs(600) {
                last_maint = Instant::now();
                let _ = history::prune(&st.db.lock().unwrap(), s.retention_days);
                if s.modules.storage {
                    scheduled_scans(&app, &st);
                }
                if s.modules.programs && crate::programs::winget_due(&st) {
                    let a = app.clone();
                    std::thread::spawn(move || {
                        let _ = crate::programs::winget_check(&a.state::<State>());
                    });
                }
            }
            tick += 1;
            let ms = if visible { s.interval_fg_ms } else { s.interval_bg_ms };
            st.sleep(Duration::from_millis(ms.max(500)));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_procs_keeps_big_and_busy_once() {
        let mut groups: Vec<Value> = (0..40u64).map(|i| json!({ "name": format!("g{i}"), "mem": 1000 - i, "cpu": 0.0 })).collect();
        groups[39]["cpu"] = json!(12.34); // small but busy
        groups[0]["cpu"] = json!(5.0);
        let snap = json!({
            "windows": { "groups": groups, "cpu": { "temp": 71.6, "total": 33.33, "cores": [12.4, 80.0] } },
            "wsl": { "per_distro": [{ "name": "docker-desktop", "groups": [{ "name": "x", "rss": 9999 }] }, { "name": "Ubuntu", "groups": [{ "name": "Node.js", "rss": 100 << 20, "procs": [{ "rss": 60 << 20 }, { "rss": 1000 }] }] }], "vm": { "cache": 77 } },
            "docker": { "engines": [{ "label": "Docker Desktop", "containers": [{ "name": "db", "state": "running", "mem": 7000 }, { "name": "off", "state": "exited", "mem": 0 }] }] },
        });
        let v = top_procs(&snap);
        let v = v.as_array().unwrap();
        assert_eq!(v.len(), 30); // 2 busy + 25 biggest + the others + cache + total
        assert_eq!(v[0], json!(["l:Ubuntu", "Node.js", 100 << 20, null, [60]]));
        assert!(v.contains(&json!(["c:Docker Desktop", "db", 7000, null])));
        assert_eq!(v[28], json!(["k", "", 77, null]));
        assert_eq!(v[29], json!(["t", "", 72, 33.3, [12, 80]]));
        let win: u64 = v.iter().filter(|p| p[0] == "w").map(|p| p[2].as_u64().unwrap()).sum();
        assert_eq!(win, (0..40u64).map(|i| 1000 - i).sum::<u64>()); // the map adds up
        assert_eq!(v.iter().filter(|p| p[1] == "g0").count(), 1);
        assert!(v.iter().any(|p| p[1] == "g39" && p[3] == 12.3));
        assert!(!v.iter().any(|p| p[1] == "x" || p[1] == "off"));
    }
}
