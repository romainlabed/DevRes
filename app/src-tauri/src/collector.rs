//! Shared state and the collection loop (snapshot → UI event, history, alerts, scheduled scans).

use crate::agent::{self, Pool};
use crate::docker::{self, Engine};
use crate::history::{self, Sample};
use crate::settings::Settings;
use crate::util::mask_cmd;
use crate::{winsys, wsl};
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
        n if n.starts_with(".devres-agent") => "DevRes".into(),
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

fn group_procs(snap: &Value, clk: f64) -> Vec<Value> {
    let mut m: HashMap<String, (u64, f64, Vec<Value>)> = HashMap::new();
    for p in snap["procs"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or("");
        let cmd = p["cmd"].as_str().unwrap_or("");
        let e = m.entry(family(name, cmd)).or_default();
        e.0 += p["rss"].as_u64().unwrap_or(0);
        e.1 += p["cpu_ticks"].as_f64().unwrap_or(0.0) / clk;
        e.2.push(json!({
            "pid": p["pid"], "name": name, "cmd": mask_cmd(cmd), "rss": p["rss"],
            "cpu": p["cpu_ticks"].as_f64().unwrap_or(0.0) / clk,
        }));
    }
    let mut v: Vec<Value> = m
        .into_iter()
        .map(|(name, (rss, cpu, mut procs))| {
            procs.sort_by_key(|p| std::cmp::Reverse(p["rss"].as_u64().unwrap_or(0)));
            let count = procs.len();
            procs.truncate(15);
            json!({ "name": name, "count": count, "rss": rss, "cpu": cpu, "procs": procs })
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
        let mem = winsys::memory(st.pdh.lock().unwrap().as_ref());
        let groups = winsys::process_groups(&mut st.sys.lock().unwrap());
        out["windows"] = json!({ "mem": mem, "groups": groups });
    }

    let distros = wsl::list();
    let running: Vec<String> = distros.iter().filter(|d| d.running && d.version == 2).map(|d| d.name.clone()).collect();
    if !st.visible.load(Ordering::Relaxed) {
        st.pool.retain(&[]);
    } else {
        st.pool.retain(&running);
    }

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
                        "name": d, "ok": true, "groups": group_procs(&v, clk), "services": services,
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
            let cs = docker::containers(&e.transport, &st.pool);
            let df = st.docker_df.read().unwrap().get(&e.id).cloned();
            list.push(json!({
                "id": e.id, "label": e.label, "transport": e.transport,
                "containers": cs.as_ref().ok(), "error": cs.as_ref().err(),
                "df": df.as_ref().map(|d| &d.1), "df_ts": df.as_ref().map(|d| d.0),
            }));
        }
        out["docker"] = json!({ "engines": list });
    }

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
    let mut fire: Vec<(String, String)> = Vec::new();
    let vm = &snap["wsl"]["vm"];
    if let (Some(total), Some(free), Some(cache)) = (vm["total"].as_u64(), vm["free"].as_u64(), vm["cache"].as_u64()) {
        let used = total - free;
        if gb(used) > s.alerts.wsl_total_gb && gb(cache) > s.alerts.wsl_cache_gb {
            fire.push(("wsl".into(), if fr {
                format!("WSL utilise {:.1} Go dont {:.1} Go de cache récupérable", gb(used), gb(cache))
            } else {
                format!("WSL uses {:.1} GB, {:.1} GB of it reclaimable cache", gb(used), gb(cache))
            }));
        }
    }
    for v in snap["storage"]["volumes"].as_array().into_iter().flatten() {
        let (total, free) = (v["total"].as_u64().unwrap_or(0), v["free"].as_u64().unwrap_or(0));
        if total > 0 && (free as f64 / total as f64) * 100.0 < s.alerts.disk_free_pct {
            let m = v["mount"].as_str().unwrap_or("");
            fire.push((format!("vol:{m}"), if fr {
                format!("{m} : plus que {:.0} Go libres", gb(free))
            } else {
                format!("{m}: only {:.0} GB free", gb(free))
            }));
        }
    }
    for v in snap["storage"]["vhdx"].as_array().into_iter().flatten() {
        if let Some(r) = v["reclaimable"].as_u64() {
            if gb(r) > s.alerts.vhdx_bloat_gb {
                let o = v["owner"].as_str().unwrap_or("");
                fire.push((format!("vhdx:{o}"), if fr {
                    format!("Le disque virtuel de {o} peut rendre {:.0} Go à Windows", gb(r))
                } else {
                    format!("{o}'s virtual disk could give {:.0} GB back to Windows", gb(r))
                }));
            }
        }
    }
    let now = history::now();
    let mut done = st.alerted.lock().unwrap();
    for (key, body) in fire {
        if done.get(&key).is_some_and(|t| now - t < 6 * 3600) {
            continue;
        }
        done.insert(key, now);
        use tauri_plugin_notification::NotificationExt;
        let _ = app.notification().builder().title("DevRes").body(body).show();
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
            let activity = last_record.elapsed() >= Duration::from_secs(30);
            if activity || last_sample.elapsed() >= Duration::from_secs(5) {
                record(&st, &snap, activity);
                last_sample = Instant::now();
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
