//! AI assistant: a coding agent installed in WSL (Claude Code, Codex, Antigravity) behind a small panel.
//! It has its own tools (commands, files, web) plus Atlas's, served by mcp.rs. The access level decides what asks first.

use crate::agents::{self, Answer, Ask, Out, Proto, Start, MCP};
use crate::collector::State;
use crate::util::{cmd, decode};
use crate::{tools, wsl};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const SERVICE: &str = "DevRes"; // Windows credential name: keep it, the MCP token is under it

pub fn set_key(name: &str, key: &str) -> Result<(), String> {
    let e = keyring::Entry::new(SERVICE, name).map_err(|e| e.to_string())?;
    if key.is_empty() {
        let _ = e.delete_credential();
        Ok(())
    } else {
        e.set_password(key).map_err(|e| e.to_string())
    }
}

pub fn key(name: &str) -> Result<String, String> {
    keyring::Entry::new(SERVICE, name).and_then(|e| e.get_password()).map_err(|_| "no key saved".to_string())
}

/// The API keys of versions up to 1.0: nothing uses them any more.
pub fn forget_api_keys() {
    for provider in ["claude", "openai"] {
        let _ = set_key(provider, "");
    }
}

const GB: f64 = 1_073_741_824.0;

/// "1.4 GB" / "350 MB" for messages to the model and the MCP client.
pub fn human_bytes(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / GB)
    } else {
        format!("{} MB", b >> 20)
    }
}
fn gb(v: &Value) -> Value {
    v.as_u64().map(|b| json!((b as f64 / GB * 100.0).round() / 100.0)).unwrap_or(Value::Null)
}

/// State of the PC for an agent: aggregated numbers and names, command lines masked.
pub fn payload(st: &State) -> Value {
    let snap = st.last.read().unwrap().clone();
    let w = &snap["windows"]["mem"];
    let vm = &snap["wsl"]["vm"];
    let distros: Vec<Value> = snap["wsl"]["per_distro"].as_array().into_iter().flatten().map(|d| {
        json!({
            "name": d["name"],
            "groups_gb": d["groups"].as_array().into_iter().flatten().take(12).map(|g| {
                json!({
                    "name": g["name"], "processes": g["count"], "rss_gb": gb(&g["rss"]), "cpu_seconds": g["cpu"],
                    "top_commands": g["procs"].as_array().into_iter().flatten().take(3).map(|p| p["cmd"].clone()).collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
            "services": d["services"].as_array().into_iter().flatten().take(12).map(|s| json!({ "name": s["name"], "mem_gb": gb(&s["mem"]) })).collect::<Vec<_>>(),
            "disk_used_gb": gb(&d["df"]["used"]),
        })
    }).collect();
    let containers: Vec<Value> = snap["docker"]["engines"].as_array().into_iter().flatten().flat_map(|e| {
        e["containers"].as_array().cloned().unwrap_or_default().into_iter().map(|c| json!({
            "name": c["name"], "image": c["image"], "state": c["state"], "status": c["status"],
            "compose_project": c["project"], "mem_gb": gb(&c["mem"]), "cache_gb": gb(&c["file"]),
        }))
    }).collect();
    let settings = st.settings.read().unwrap().clone();
    let active = crate::profiles::active(st).map(|p| p.id);
    let cpu = &snap["windows"]["cpu"];
    let io = &snap["windows"]["io"];
    let mb = |v: &Value| v.as_f64().map(|b| (b / 1_048_576.0 * 10.0).round() / 10.0);
    let pct = |v: &Value| v.as_f64().map(|p| (p * 10.0).round() / 10.0);
    json!({
        "local_time": crate::history::local(&st.db.lock().unwrap(), crate::history::now()),
        "processor": { "used_pct": pct(&cpu["total"]), "temp_c": cpu["temp"], "threads": cpu["cores"].as_array().map(Vec::len) },
        "graphics_cards": snap["windows"]["gpus"].as_array().into_iter().flatten().map(|g| json!({
            "name": g["name"], "used_pct": pct(&g["util"]), "video_memory_used_gb": gb(&g["used"]), "video_memory_total_gb": gb(&g["total"]), "temp_c": g["temp"],
            "top": g["procs"].as_array().into_iter().flatten().filter(|p| p[1].as_f64().unwrap_or(0.0) >= 1.0).take(5).map(|p| json!([p[0], pct(&p[1])])).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "disk_and_network": { "busiest_disk_pct": pct(&io["busy"]), "read_mb_s": mb(&io["read"]), "write_mb_s": mb(&io["write"]), "download_mb_s": mb(&io["down"]), "upload_mb_s": mb(&io["up"]) },
        "busy_in_background": snap["windows"]["hogs"].as_array().into_iter().flatten().map(|h| json!({ "name": h["name"], "cpu_pct": pct(&h["cpu"]), "minutes": h["secs"].as_i64().map(|s| s / 60) })).collect::<Vec<_>>(),
        "cpu_priorities": { "first": settings.cpu.protect, "slow": settings.cpu.slow, "slowing_now": snap["windows"]["priority"]["slowing"] },
        "profiles": settings.profiles.iter().map(|p| json!({ "id": p.id, "name": p.name, "active": active.as_ref() == Some(&p.id) })).collect::<Vec<_>>(),
        "automatic_tasks": settings.rules.iter().map(|r| json!({ "enabled": r.enabled, "metric": r.metric, "above": r.above, "minutes": r.minutes, "action": r.action })).collect::<Vec<_>>(),
        "windows_ram": { "total_gb": gb(&w["total"]), "used_gb": gb(&w["used"]), "standby_gb": gb(&w["standby"]), "compressed_gb": gb(&w["compressed"]), "vmmem_wsl_gb": gb(&w["vmmem"]) },
        // every app above 100 MB: the model can tell background bloat (updaters, launchers) from what the user works with
        "windows_apps": snap["windows"]["groups"].as_array().into_iter().flatten().filter(|g| g["mem"].as_u64().unwrap_or(0) >= 100 << 20).take(40).map(|g| json!({
            "name": g["name"], "processes": g["count"], "gb": gb(&g["mem"]), "cpu_pct": g["cpu"], "system": crate::winsys::protected_name(g["name"].as_str().unwrap_or("")),
        })).collect::<Vec<_>>(),
        "wsl_vm": { "total_gb": gb(&vm["total"]), "programs_gb": gb(&vm["real"]), "cache_gb": gb(&vm["cache"]), "swap_used_gb": gb(&vm["swap_used"]) },
        "distros": distros,
        "containers": containers,
        "volumes": snap["storage"]["volumes"].as_array().into_iter().flatten().map(|v| json!({ "mount": v["mount"], "total_gb": gb(&v["total"]), "free_gb": gb(&v["free"]) })).collect::<Vec<_>>(),
        "installed_programs": programs_for_ai(st),
        "virtual_disks": snap["storage"]["vhdx"].as_array().into_iter().flatten().map(|v| json!({ "owner": v["owner"], "on_windows_gb": gb(&v["allocated"]), "used_inside_gb": gb(&v["used"]), "sparse": v["sparse"] })).collect::<Vec<_>>(),
    })
}

/// Biggest installed programs with their age and last use.
fn programs_for_ai(st: &State) -> Value {
    if !st.settings.read().unwrap().modules.programs {
        return Value::Null;
    }
    let now = crate::history::now();
    let list = crate::programs::cached(st);
    let mut items: Vec<&Value> = list["items"].as_array().into_iter().flatten().filter(|p| p["hidden"] != true).collect();
    items.sort_by_key(|p| std::cmp::Reverse(p["size"].as_u64().unwrap_or(0)));
    let days = |v: &Value| v.as_i64().map(|t| (now - t) / 86400);
    json!({
        "note": "the Programs page of Atlas uninstalls with warnings and cleans leftovers: prefer sending the user there",
        "items": items.iter().take(40).map(|p| json!({
            "name": p["name"], "publisher": p["publisher"], "version": p["version"], "size_gb": gb(&p["size"]),
            "installed_days_ago": days(&p["installed"]), "last_used_days_ago": days(&p["last_used"]),
            "shared_runtime": p["runtime"], "risk": p["risk"], "toolchain": p["toolchain"],
        })).collect::<Vec<_>>(),
    })
}

// ---------- tools ----------

/// (name, description, JSON schema of the input)
pub fn tool_defs() -> Vec<(&'static str, &'static str, Value)> {
    let empty = json!({ "type": "object", "properties": {}, "additionalProperties": false });
    vec![
        ("overview", "Current state of the PC: processor, temperatures, graphics cards, disk and network activity, RAM (Windows, WSL VM, distros, Docker containers), disks, programs busy in the background, CPU priorities, usage profiles and automatic tasks. Start here.", empty.clone()),
        ("list_cleanups", "Everything Atlas found that can be freed now: WSL cache, idle services and containers, unused Docker images/volumes/build cache, bloated virtual disks, old dev caches. Each item has an id to use in execute_actions.", empty),
        ("list_processes", "Running programs with the RAM, processor and graphics card they use: Windows apps, WSL processes, Docker containers. Each has the ids of what can be done to it, for execute_actions: close it, force it to stop, or change its CPU priority (first, slow, normal) without closing it. System processes are never listed.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "sort_by": { "type": "string", "enum": ["ram", "cpu", "gpu"], "description": "default ram; use cpu when the PC is slow or hot, gpu for the graphics card" },
                "min_mb": { "type": "integer", "description": "smallest memory considered, default 150; programs using 1 % of the CPU or graphics card are always listed" }
            }
        })),
        ("history", "What happened earlier, up to 7 days back: average and peak of the processor, RAM and graphics card, when the peak was, and the programs behind it. For questions such as why the PC was slow at 3 pm: work out the minutes from local_time.", json!({
            "type": "object", "additionalProperties": false, "required": ["from_minutes_ago"],
            "properties": {
                "from_minutes_ago": { "type": "integer", "description": "start of the period, at most 10080" },
                "to_minutes_ago": { "type": "integer", "description": "end of the period, default 0 (now)" }
            }
        })),
        ("find_dev_caches", "Rescans package and build caches (node_modules, target/, .venv, npm, cargo, pip, gradle, maven, nuget…) in WSL distros and on Windows, keeping those untouched for at least min_idle_days. Slower: a few seconds to a minute.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "min_idle_days": { "type": "integer", "description": "default 30" },
                "distro": { "type": "string", "description": "only this WSL distro (skips Windows caches)" }
            }
        })),
        ("find_duplicates", "Finds identical files in a Windows folder (default: the user's profile; app data, hidden folders and node_modules are skipped). The oldest copy is kept; each item is one extra copy. Slow on big folders.", json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "folder": { "type": "string", "description": "absolute Windows path, default the user profile" },
                "min_mb": { "type": "integer", "description": "smallest file size considered, default 10" }
            }
        })),
        ("propose_profile", "Drafts a usage profile (gaming, work, chill…): what to close, stop or prioritize when the user switches to it. Opens as a draft the user edits and saves; nothing runs. Call list_processes first and use only names of Windows apps that run now. It cannot hold programs to launch or commands: the user adds those.", json!({
            "type": "object", "additionalProperties": false, "required": ["name", "summary"],
            "properties": {
                "name": { "type": "string" },
                "summary": { "type": "string", "description": "one or two sentences: what it frees and what it costs" },
                "quit": { "type": "array", "items": { "type": "string" }, "description": "Windows apps to close gently" },
                "docker": { "type": "string", "enum": ["keep", "stop_idle", "stop", "pause"], "description": "running containers; pause frees CPU, not RAM" },
                "wsl": { "type": "string", "enum": ["keep", "stop_idle", "stop"], "description": "prefer stop_idle: it asks when WSL is in use" },
                "idle_minutes": { "type": "integer", "description": "for stop_idle, default 30" },
                "drop_caches": { "type": "boolean" },
                "protect": { "type": "array", "items": { "type": "string" }, "description": "apps that get the CPU first (a game, a voice call)" },
                "slow": { "type": "array", "items": { "type": "string" }, "description": "apps slowed while the CPU is saturated" }
            }
        })),
        ("propose_switch", "Opens the preview of an existing usage profile (ids in overview), or of leaving the active one. The user checks the steps and starts it; nothing runs before.", json!({
            "type": "object", "additionalProperties": false, "required": ["profile_id"],
            "properties": { "profile_id": { "type": "string", "description": "empty string = leave the active profile" } }
        })),
        ("propose_rule", "Drafts an automatic task that Atlas then runs by itself, without AI: when a value stays above a limit, warn, clear the WSL cache, or suggest a profile. The user saves it or not.", json!({
            "type": "object", "additionalProperties": false, "required": ["metric", "above", "minutes", "action", "summary"],
            "properties": {
                "metric": { "type": "string", "enum": ["ram", "cpu", "wsl_cache"] },
                "above": { "type": "number", "description": "% of the PC for ram and cpu, GB for wsl_cache" },
                "minutes": { "type": "integer", "description": "how long above before it runs, 1 to 240" },
                "action": { "type": "string", "enum": ["notify", "drop_caches", "profile"] },
                "profile_id": { "type": "string", "description": "for the action profile, from overview" },
                "summary": { "type": "string", "description": "one sentence: what it is for" }
            }
        })),
        ("execute_actions", "Runs actions found by Atlas and shows them in the panel. Only ids returned by list_cleanups, list_processes, find_dev_caches or find_duplicates are accepted. Depending on the access the user gave, some wait for their approval: the call returns once they answered, with what each one freed.", json!({
            "type": "object", "additionalProperties": false, "required": ["summary", "items"],
            "properties": {
                "summary": { "type": "string", "description": "one or two sentences: what this frees and why" },
                "items": { "type": "array", "items": {
                    "type": "object", "additionalProperties": false, "required": ["id", "reason"],
                    "properties": { "id": { "type": "string" }, "reason": { "type": "string", "description": "why this one, in a short sentence" } }
                } }
            }
        })),
    ]
}

// ---------- the agent's process ----------

/// An unused agent is closed after this long: it takes a few hundred MB, and starts again in a few seconds.
const IDLE: Duration = Duration::from_secs(5 * 60);
const START: Duration = Duration::from_secs(60);

/// What a WSL distro tells once: the PATH of the user's own shell (the agents are often installed where only its
/// startup files point to), the assistant's folder, and this program seen from there.
#[derive(Clone)]
struct Env {
    distro: String,
    path: String,
    cwd: String,
    exe: String,
}

static ENV: Mutex<Option<Env>> = Mutex::new(None);

fn env(wanted: &str) -> Result<Env, String> {
    let mut known = ENV.lock().unwrap();
    if let Some(e) = known.as_ref().filter(|e| wanted.is_empty() || e.distro == wanted) {
        return Ok(e.clone());
    }
    let all = wsl::list();
    let distro = match wanted {
        "" => all.iter().find(|d| d.default && !d.name.starts_with("docker-desktop")).or(all.iter().find(|d| !d.name.starts_with("docker-desktop"))),
        w => all.iter().find(|d| d.name == w),
    };
    let distro = distro.ok_or("no_wsl")?.name.clone();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
    let ask = |args: &[&str]| -> Result<String, String> {
        let o = cmd("wsl.exe").args(["-d", &distro, "-e"]).args(args).stdin(Stdio::null()).output().map_err(|e| e.to_string())?;
        if o.status.success() { Ok(decode(&o.stdout)) } else { Err(format!("{distro}: {}", (decode(&o.stdout) + &decode(&o.stderr)).trim())) }
    };
    let about = ask(&["sh", "-c", r#"d="$HOME/.atlas/assistant"; mkdir -p "$d" && echo "$d" && wslpath -u "$1" && getent passwd "$(id -u)" | cut -d: -f7"#, "sh", &exe])?;
    let mut l = about.lines().map(|l| l.trim().to_string());
    let (cwd, exe) = (l.next().unwrap_or_default(), l.next().unwrap_or_default());
    let shell = l.next().filter(|s| !s.is_empty()).unwrap_or("/bin/sh".into());
    let out = ask(&[&shell, "-lic", r#"printf '\n<<%s>>\n' "$PATH""#])?;
    let path = out.rsplit_once("<<").and_then(|(_, r)| r.split_once(">>")).map(|(p, _)| p.to_string()).ok_or(format!("{shell}: no PATH"))?;
    // tests: a folder of fake agents (scripts/fake-agent), as a WSL path
    let path = std::env::var("DEVRES_AGENT_PATH").map(|p| format!("{p}:{path}")).unwrap_or(path);
    let e = Env { distro, path, cwd, exe };
    *known = Some(e.clone());
    Ok(e)
}

/// Runs an agent's program in WSL. It writes its process id on stderr first; 127 = not installed.
fn command(e: &Env, program: &str, args: &[String]) -> std::process::Command {
    let mut c = cmd("wsl.exe");
    c.args(["-d", &e.distro, "--cd", &e.cwd, "-e", "env", &format!("PATH={}", e.path), "sh", "-c", r#"echo "$$" >&2; command -v "$1" >/dev/null || exit 127; exec "$@""#, "sh", program]).args(args);
    c
}

struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    distro: String,
    errors: Arc<Mutex<String>>, // first line: the process id in WSL
}

impl Process {
    /// `line` gets each line written, then None at the end.
    fn spawn(e: &Env, program: &str, args: &[String], line: impl Fn(Option<String>) + Send + 'static) -> Result<Self, String> {
        let mut child = command(e, program, args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        std::thread::spawn(move || {
            for l in BufReader::new(stdout).split(b'\n').map_while(Result::ok) {
                line(Some(String::from_utf8_lossy(&l).into_owned()));
            }
            line(None);
        });
        let errors = Arc::new(Mutex::new(String::new()));
        let kept = errors.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let mut k = kept.lock().unwrap();
                if k.len() < 100_000 {
                    k.push_str(&String::from_utf8_lossy(&l));
                    k.push('\n');
                }
            }
        });
        Ok(Self { stdin: child.stdin.take(), child, distro: e.distro.clone(), errors })
    }

    fn write(&mut self, msgs: Vec<Value>) {
        for m in msgs {
            if let Some(i) = &mut self.stdin {
                let _ = i.write_all(format!("{m}\n").as_bytes()).and_then(|_| i.flush());
            }
        }
    }

    fn wait(&mut self, d: Duration) -> Option<i32> {
        let end = Instant::now() + d;
        while Instant::now() < end {
            if let Ok(Some(s)) = self.child.try_wait() {
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    /// Why it stopped by itself.
    fn reason(&mut self) -> String {
        if self.wait(Duration::from_secs(3)) == Some(127) {
            *ENV.lock().unwrap() = None; // it may be installed meanwhile, in a new folder
            return "agent_missing".into();
        }
        let e = self.errors.lock().unwrap();
        let l: Vec<&str> = e.lines().skip(1).filter(|l| !l.trim().is_empty()).collect();
        if l.is_empty() { "agent_stopped".into() } else { l[l.len().saturating_sub(8)..].join("\n") }
    }

    fn pid(&self) -> Option<String> {
        self.errors.lock().unwrap().lines().next().map(|l| l.trim().to_string()).filter(|p| p.parse::<u32>().is_ok_and(|p| p > 1))
    }

    /// The end of its input tells it to leave; by force after a moment.
    fn stop(mut self, grace: Duration) {
        self.stdin = None;
        if self.wait(grace).is_some() {
            return;
        }
        if let Some(pid) = self.pid() {
            let _ = cmd("wsl.exe").args(["-d", &self.distro, "-e", "kill", "-TERM", &pid]).status();
        }
        self.wait(Duration::from_secs(2));
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

// ---------- models and limits ----------

const INFO: &str = "ai:agents";

/// Per agent: models, defaults, limits, error, checked_at. As last seen.
pub fn agents_info(st: &State) -> Value {
    crate::history::get_scan(&st.db.lock().unwrap(), INFO).map(|x| x.1).unwrap_or(json!({}))
}

fn save_info(app: &AppHandle, agent: &str, fields: Value) {
    let st = app.state::<State>();
    let db = st.db.lock().unwrap();
    let mut all = crate::history::get_scan(&db, INFO).map(|x| x.1).unwrap_or(json!({}));
    for (k, v) in fields.as_object().into_iter().flatten() {
        all[agent][k] = v.clone();
    }
    let _ = crate::history::save_scan(&db, INFO, &all);
    drop(db);
    let _ = app.emit("ai-agents", all);
}

fn output(e: &Env, program: &str, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (tx, rx) = channel();
    let mut p = Process::spawn(e, program, &args, move |l| { let _ = tx.send(l); })?;
    p.stdin = None;
    let (mut text, end) = (String::new(), Instant::now() + START);
    loop {
        match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Some(l)) => text += &(l + "\n"),
            Ok(None) => return match p.wait(Duration::from_secs(3)) { Some(0) => Ok(text), _ => Err(p.reason()) },
            Err(_) => { p.stop(Duration::ZERO); return Err("agent_silent".into()); }
        }
    }
}

/// Starts an agent without a conversation, until it has told `wanted` things about itself. Costs no tokens.
fn ask_agent(app: &AppHandle, e: &Env, agent: &str, mut wanted: u8) -> Result<(), String> {
    let mut proto = Proto::new(Start { agent: agent.into(), probe: true, cwd: "/tmp".into(), ..Default::default() });
    let (tx, rx) = channel();
    let mut p = Process::spawn(e, agents::program(agent), &proto.args(), move |l| { let _ = tx.send(l); })?;
    p.write(proto.hello());
    let end = Instant::now() + START;
    let mut result = Ok(());
    while wanted > 0 {
        let line = match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            Ok(Some(l)) => l,
            Ok(None) => return Err(p.reason()),
            Err(_) => { result = Err("agent_silent".to_string()); break; }
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        for out in proto.read(&v) {
            let mut told = |k: &str, v: Value| { wanted = wanted.saturating_sub(1); save_info(app, agent, json!({ k: v })); };
            match out {
                Out::Write(m) => p.write(vec![m]),
                Out::Models(m) => told("models", m),
                Out::Defaults(d) => told("defaults", d),
                Out::Limits(l) => told("limits", l),
                Out::Done(e) => { result = e.map_or(Ok(()), Err); wanted = 0; }
                _ => {}
            }
        }
    }
    std::thread::spawn(move || p.stop(Duration::from_secs(3)));
    result
}

fn probe(app: &AppHandle, e: &Env, agent: &str) -> Result<(), String> {
    if agent != "antigravity" {
        return ask_agent(app, e, agent, 3);
    }
    std::thread::scope(|s| {
        s.spawn(|| {
            if let Ok(t) = output(e, "agy", &["usage", "--json"]) {
                save_info(app, agent, json!({ "limits": agents::antigravity_limits(&serde_json::from_str(&t).unwrap_or_default()) }));
            }
        });
        s.spawn(|| ask_agent(app, e, agent, 1));
        let models = agents::antigravity_models(&output(e, "agy", &["models"])?);
        if models.as_array().is_none_or(|m| m.is_empty()) {
            return Err("not_signed_in".into());
        }
        save_info(app, agent, json!({ "models": models }));
        Ok(())
    })
}

/// Looks again at the agents: installed, signed in, models, limits.
pub fn refresh(app: &AppHandle) -> Result<Value, String> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    let st = app.state::<State>();
    *ENV.lock().unwrap() = None;
    let distro = st.settings.read().unwrap().ai.distro.clone();
    let e = env(&distro)?;
    std::thread::scope(|s| {
        for agent in agents::AGENTS {
            let e = &e;
            s.spawn(move || {
                let error = probe(app, e, agent).err();
                save_info(app, agent, json!({ "error": error, "checked_at": crate::history::now() }));
            });
        }
    });
    Ok(agents_info(&st))
}

// ---------- conversation ----------

enum Cmd {
    Prompt(String),
    Answer(String, Answer),
    Interrupt,
    Stop,
    /// from the process started as number n; None = it ended
    Line(u32, Option<String>),
}

#[derive(serde::Serialize, Clone)]
struct Entry {
    key: String,
    /// user | text | tool | notice | error | plan | profile | switch | rule
    kind: String,
    data: Value,
}

/// The one conversation of the panel. It lives here: the window may be closed meanwhile.
#[derive(Default)]
pub struct Chat {
    id: u64, // another one after a reset: a late thread must not write in the new conversation
    agent: String,
    session: String, // the agent's own id, to carry on after its process ended
    state: &'static str, // "" (idle) | working | waiting
    entries: Vec<Entry>,
    asks: Vec<Ask>,
    /// access chosen in the panel for this conversation; None = the one of the settings
    access: Option<String>,
    allowed: HashSet<String>, // "always" answers
    context: (i64, Option<i64>),
    /// what the user did with the last actions, told with the next message
    note: Option<String>,
    tx: Option<Sender<Cmd>>,
    /// Atlas actions waiting for a yes: entry key → who waits
    plans: HashMap<String, Sender<Answer>>,
    process: Option<(String, String)>, // distro, process id
}

pub fn access(st: &State) -> String {
    let chosen = st.chat.lock().unwrap().access.clone();
    chosen.unwrap_or_else(|| st.settings.read().unwrap().ai.access.clone())
}

pub fn view(st: &State) -> Value {
    let access = access(st);
    let c = st.chat.lock().unwrap();
    json!({ "state": c.state, "entries": c.entries, "asks": c.asks, "access": access, "context": c.context.0, "context_window": c.context.1 })
}

/// Changes the conversation, unless it was replaced, and tells the panel.
fn with<T>(app: &AppHandle, id: u64, f: impl FnOnce(&mut Chat) -> T) -> Option<T> {
    let st = app.state::<State>();
    let mut c = st.chat.lock().unwrap();
    if c.id != id {
        return None;
    }
    let r = f(&mut c);
    let v = json!({ "state": c.state, "asks": c.asks, "context": c.context.0, "context_window": c.context.1 });
    drop(c);
    let _ = app.emit("ai-state", v);
    Some(r)
}

/// Adds an entry, or completes the one with the same key. `add`: the text follows what is already there.
fn entry(app: &AppHandle, id: u64, key: &str, kind: &str, data: Value, add: bool) {
    let st = app.state::<State>();
    let mut c = st.chat.lock().unwrap();
    if c.id != id {
        return;
    }
    let i = c.entries.iter().position(|e| e.key == key).unwrap_or_else(|| {
        c.entries.push(Entry { key: key.into(), kind: kind.into(), data: json!({}) });
        c.entries.len() - 1
    });
    let e = &mut c.entries[i];
    for (k, v) in data.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null()) {
        e.data[k] = match (add, e.data[k].as_str(), v.as_str()) {
            (true, Some(old), Some(new)) => json!(format!("{old}{new}")),
            _ => v.clone(),
        };
    }
    let e = e.clone();
    drop(c);
    let _ = app.emit("ai-entry", e);
}

fn stamp() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", crate::history::now(), N.fetch_add(1, Ordering::Relaxed))
}

pub fn send(app: &AppHandle, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty message".into());
    }
    let st = app.state::<State>();
    let agent = st.settings.read().unwrap().ai.agent.clone();
    if !agents::AGENTS.contains(&agent.as_str()) {
        return Err(format!("unknown agent {agent}"));
    }
    // another agent knows nothing of this conversation
    let other = { let c = st.chat.lock().unwrap(); !c.agent.is_empty() && c.agent != agent };
    if other {
        reset(app);
    }
    let id = {
        let mut c = st.chat.lock().unwrap();
        c.agent = agent;
        let full = match c.note.take() {
            Some(n) => format!("[Atlas] {n}\n\n{text}"),
            None => text.to_string(),
        };
        if !c.tx.as_ref().is_some_and(|tx| tx.send(Cmd::Prompt(full.clone())).is_ok()) {
            let (tx, rx) = channel();
            let _ = tx.send(Cmd::Prompt(full));
            c.tx = Some(tx.clone());
            let (app, id) = (app.clone(), c.id);
            std::thread::spawn(move || worker(&app, id, rx, tx));
        }
        if c.state.is_empty() {
            c.state = "working";
        }
        c.id
    };
    entry(app, id, &format!("me:{}", stamp()), "user", json!({ "text": text }), false);
    with(app, id, |_| ());
    Ok(())
}

pub fn answer(st: &State, ask: String, a: Answer) {
    let mut c = st.chat.lock().unwrap();
    if let Some(tx) = c.plans.remove(&ask) {
        let _ = tx.send(a);
    } else if let Some(tx) = &c.tx {
        let _ = tx.send(Cmd::Answer(ask, a));
    }
}

pub fn interrupt(st: &State) {
    let mut c = st.chat.lock().unwrap();
    c.plans.clear(); // nobody will answer: declined
    if let Some(tx) = &c.tx {
        let _ = tx.send(Cmd::Interrupt);
    }
}

/// A new conversation.
pub fn reset(app: &AppHandle) {
    let st = app.state::<State>();
    let mut c = st.chat.lock().unwrap();
    if let Some(tx) = &c.tx {
        let _ = tx.send(Cmd::Stop);
    }
    let id = c.id + 1;
    *c = Chat { id, ..Default::default() };
    drop(c);
    let _ = app.emit("ai-reset", view(&st));
}

pub fn set_access(app: &AppHandle, access: &str) -> Result<(), String> {
    if !matches!(access, "ask" | "auto" | "full") {
        return Err(format!("unknown access {access}"));
    }
    app.state::<State>().chat.lock().unwrap().access = Some(access.into());
    let _ = app.emit("ai-access", access);
    Ok(())
}

/// Remembers what happened to actions so the agent knows on the next message.
pub fn add_note(st: &State, note: String) {
    let mut c = st.chat.lock().unwrap();
    if c.session.is_empty() {
        return;
    }
    c.note = Some(match c.note.take() {
        Some(n) => format!("{n}\n{note}"),
        None => note,
    });
}

/// Atlas is closing: an agent in the middle of something must not go on alone.
pub fn shutdown(st: &State) {
    let p = st.chat.lock().unwrap().process.take();
    if let Some((distro, pid)) = p {
        let _ = cmd("wsl.exe").args(["-d", &distro, "-e", "kill", "-TERM", &pid]).status();
    }
}

fn system_prompt(lang: &str, access: &str, agent: &str) -> String {
    let l = if lang == "en" { "English" } else { "French, always with \"vous\"" };
    let rights = match access {
        "full" => "The user gave you full access: nothing asks them before you act. Never delete personal files, volumes or projects they did not name.",
        "auto" => "You act on your own; what looks risky is checked first.",
        _ => "The user approves each command: prefer few, clear ones.",
    };
    let sandbox = match (access, agent) {
        ("auto", "codex") => "Your sandbox cannot reach Windows: run every Windows program with escalated permissions from the start.",
        ("auto", "antigravity") => "Your sandbox hides Windows (powershell.exe not found): set BypassSandbox on every command that needs it, from the start.",
        _ => "",
    };
    format!(
        "You are the Atlas assistant. Atlas is a Windows app that watches the processor, RAM, graphics card and disks of this developer PC, its WSL distros and Docker. \
         The user talks to you from a small panel: they want their PC fast, clean and explained, not code. \
         You run inside WSL and can act on the whole computer: Linux directly, Windows through powershell.exe -NoProfile -Command '...' < /dev/null (single quotes, or the Linux shell eats the $ signs; drives are under /mnt/c, /mnt/d...), Docker if installed. {sandbox} \
         You have the user's rights, not the administrator's: Windows shows its own prompt when a command needs more. \
         Start with the tools of the MCP server {MCP}: overview for the current state, list_cleanups to free RAM or disk, list_processes (sort_by cpu, gpu or ram) when something is slow, hot or short of memory, \
         history for an earlier moment, find_dev_caches and find_duplicates for disk space. When one of their items does the job, run it with execute_actions rather than a command: the gain is measured, logged and shown, and priorities can be undone. \
         Use your own commands for everything else: services, startup apps, drivers, logs, settings, uninstalling, files. \
         To relieve the processor, prefer CPU priorities, which close nothing, over closing programs. msedgewebview2 is shared by many apps, Atlas included. \
         You are one of the processes in WSL: stopping WSL or your distro ends you, so say it first and do it last. \
         To switch to a usage profile that exists call propose_switch; to create one call propose_profile; for something done regularly without you call propose_rule. \
         Say what is lost before deleting a Docker volume or a file. {rights} \
         Messages starting with [Atlas] report what the user did with your last actions. Be brief: short paragraphs, no tables, no headings. Write in {l}."
    )
}

fn uuid() -> String {
    let h = crate::mcp::random_hex(32);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
}

/// May the agent go on without asking? Atlas's own tools ask by themselves when they must.
fn granted(ask: &Ask, access: &str, allowed: &HashSet<String>) -> bool {
    ask.kind == "permission" && (access == "full" || ask.tool == MCP || ask.tool.starts_with(&format!("mcp__{MCP}__")) || allowed.contains(&rule(ask)))
}

/// What "always in this conversation" covers: this exact command, or these files.
fn rule(ask: &Ask) -> String {
    [ask.act, &ask.tool, &ask.detail, &ask.paths.join("\n")].join("\n")
}

struct Live {
    n: u32,
    process: Process,
    proto: Proto,
    /// model, effort, access it was started with
    with: (String, String, String),
    ready: bool,
}

/// Starts the agent, or carries on its session, with the current settings.
fn open(app: &AppHandle, id: u64, n: u32, tx: &Sender<Cmd>) -> Result<Live, String> {
    let st = app.state::<State>();
    let access = access(&st);
    let s = st.settings.read().unwrap().clone();
    let (agent, session) = { let c = st.chat.lock().unwrap(); (c.agent.clone(), c.session.clone()) };
    let choice = s.ai.choice(&agent);
    let e = env(&s.ai.distro)?;
    let resume = !session.is_empty();
    let mut proto = Proto::new(Start {
        cwd: e.cwd.clone(),
        session: if !resume && agent == "claude" { uuid() } else { session },
        resume,
        model: choice.model.clone(),
        effort: choice.effort.clone(),
        access: access.clone(),
        system: system_prompt(&s.language, &access, &agent),
        mcp: (e.exe.clone(), vec!["--mcp-stdio".into(), crate::mcp::for_assistant(app)?]),
        probe: false,
        agent: agent.clone(),
    });
    let tx = tx.clone();
    let mut process = Process::spawn(&e, agents::program(&agent), &proto.args(), move |l| { let _ = tx.send(Cmd::Line(n, l)); })?;
    process.write(proto.hello());
    with(app, id, |c| c.asks.clear());
    Ok(Live { n, process, proto, with: (choice.model, choice.effort, access), ready: false })
}

/// Everything about a conversation while it has a process, or is about to. One at a time per conversation.
fn worker(app: &AppHandle, id: u64, rx: Receiver<Cmd>, tx: Sender<Cmd>) {
    let st = app.state::<State>();
    let mut queue: VecDeque<String> = VecDeque::new();
    let mut live: Option<Live> = None;
    let (mut n, mut working, mut interrupted) = (0, false, false);
    // end of a turn, whatever the reason
    let finish = |error: Option<String>, more: bool| {
        if let Some(e) = error {
            entry(app, id, &format!("error:{}", stamp()), "error", json!({ "text": e }), false);
        }
        let cut: Vec<String> = with(app, id, |c| {
            c.asks.clear();
            c.plans.clear();
            c.state = if more { "working" } else { "" };
            c.entries.iter().filter(|e| e.kind == "tool" && e.data["status"] == "running").map(|e| e.key.clone()).collect()
        }).unwrap_or_default();
        for k in cut {
            entry(app, id, &k, "tool", json!({ "status": "failed" }), false);
        }
    };
    loop {
        if !working && !queue.is_empty() {
            let choice = { let s = st.settings.read().unwrap(); s.ai.choice(&s.ai.agent) };
            let want = (choice.model, choice.effort, access(&st));
            if live.as_ref().is_some_and(|l| l.with != want) {
                live.take().unwrap().process.stop(Duration::from_secs(3)); // same session, with the new model or access
            }
            match &mut live {
                Some(l) if l.ready => {
                    let text = queue.pop_front().unwrap();
                    let msgs = l.proto.prompt(&text);
                    l.process.write(msgs);
                    (working, interrupted) = (true, false);
                    let p = l.process.pid().map(|p| (l.process.distro.clone(), p));
                    with(app, id, |c| { c.state = "working"; c.process = p; });
                }
                Some(_) => {}
                None => {
                    n += 1;
                    match open(app, id, n, &tx) {
                        Ok(l) => live = Some(l),
                        Err(e) => { queue.clear(); finish(Some(e), false); }
                    }
                }
            }
        }
        let starting = live.as_ref().is_some_and(|l| !l.ready) && !queue.is_empty();
        let idle = !working && queue.is_empty();
        let wait = if starting { START } else if idle && live.is_none() { Duration::ZERO } else { IDLE };
        let cmd = match rx.recv_timeout(wait) {
            Ok(c) => c,
            Err(_) if starting => {
                live.take().unwrap().process.stop(Duration::ZERO);
                queue.clear();
                finish(Some("agent_silent".into()), false);
                continue;
            }
            Err(_) if idle => {
                // a message may arrive right now: checked and removed under the same lock as `send`
                let mut c = st.chat.lock().unwrap();
                match rx.try_recv() {
                    Ok(cmd) if c.id == id => { drop(c); cmd }
                    _ => {
                        if c.id == id {
                            c.tx = None;
                            c.process = None;
                        }
                        drop(c);
                        if let Some(l) = live { l.process.stop(Duration::from_secs(3)) }
                        return;
                    }
                }
            }
            Err(_) => continue,
        };
        match cmd {
            Cmd::Prompt(t) => queue.push_back(t),
            Cmd::Stop => {
                if let Some(l) = live { l.process.stop(if working { Duration::ZERO } else { Duration::from_secs(3) }) }
                return;
            }
            Cmd::Answer(ask, a) => {
                let ask = with(app, id, |c| {
                    let i = c.asks.iter().position(|x| x.id == ask)?;
                    let ask = c.asks.remove(i);
                    if a.allow && a.always {
                        c.allowed.insert(rule(&ask));
                    }
                    if c.asks.is_empty() && c.plans.is_empty() {
                        c.state = "working";
                    }
                    Some(ask)
                }).flatten();
                if let (Some(ask), Some(l)) = (ask, &mut live) {
                    let m = l.proto.answer(&ask, &a);
                    l.process.write(vec![m]);
                }
            }
            Cmd::Interrupt => {
                queue.clear();
                match &mut live {
                    Some(l) if working && !interrupted => {
                        let m = l.proto.interrupt();
                        l.process.write(m);
                        interrupted = true;
                        with(app, id, |c| c.asks.clear());
                    }
                    // still there: the second click stops it for good
                    _ => {
                        if let Some(l) = live.take() { l.process.stop(Duration::ZERO) }
                        working = false;
                        finish(None, false);
                    }
                }
            }
            Cmd::Line(k, _) if live.as_ref().map(|l| l.n) != Some(k) => {}
            Cmd::Line(_, None) => {
                let mut l = live.take().unwrap();
                let why = l.process.reason();
                if !l.ready && l.proto.start.resume {
                    with(app, id, |c| c.session.clear()); // it may not know this session any more: start afresh next time
                }
                if working || !queue.is_empty() {
                    queue.clear();
                    finish((!interrupted).then_some(why), false);
                }
                working = false;
            }
            Cmd::Line(_, Some(line)) => {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                let l = live.as_mut().unwrap();
                for out in l.proto.read(&v) {
                    match out {
                        Out::Write(m) => l.process.write(vec![m]),
                        Out::Ready => l.ready = true,
                        Out::Busy => if !working {
                            working = true; // a turn it starts by itself, when its background work ends
                            with(app, id, |c| c.state = "working");
                        },
                        Out::Session(s) => { with(app, id, |c| c.session = s); }
                        Out::Ask(ask) => {
                            let level = access(&st);
                            let yes = with(app, id, |c| granted(&ask, &level, &c.allowed)).unwrap_or(false);
                            if yes {
                                let m = l.proto.answer(&ask, &Answer { allow: true, ..Default::default() });
                                l.process.write(vec![m]);
                            } else {
                                with(app, id, |c| { c.asks.push(ask); c.state = "waiting"; });
                            }
                        }
                        Out::Answered(a) => { with(app, id, |c| { c.asks.retain(|x| x.id != a); if c.state == "waiting" && c.asks.is_empty() && c.plans.is_empty() { c.state = "working"; } }); }
                        Out::Entry { kind: "thinking", .. } | Out::Delta { kind: "thinking", .. } => {}
                        Out::Entry { key, kind, data } => entry(app, id, &key, kind, data, false),
                        Out::Delta { key, kind, text } => entry(app, id, &key, kind, json!({ "text": text }), true),
                        Out::Context(used, window) => { with(app, id, |c| c.context = (if used > 0 { used } else { c.context.0 }, window.or(c.context.1))); }
                        Out::Models(m) => save_info(app, &l.proto.start.agent, json!({ "models": m })),
                        Out::Limits(x) => save_info(app, &l.proto.start.agent, json!({ "limits": x })),
                        Out::Defaults(_) => {}
                        Out::Done(error) => {
                            working = false;
                            if !l.ready {
                                queue.clear(); // it did not even start
                            }
                            finish(error, !queue.is_empty());
                        }
                    }
                }
            }
        }
    }
}

// ---------- Atlas's own tools, called by the assistant ----------

/// Runs a tool of Atlas for the assistant. Proposals become cards in the panel.
pub fn run_tool(app: &AppHandle, name: &str, input: &Value) -> Result<Value, String> {
    let st = app.state::<State>();
    if name == "execute_actions" {
        return execute(app, input);
    }
    let (kind, data, said) = match name {
        "propose_switch" => {
            let id = input["profile_id"].as_str().unwrap_or("");
            let name = st.settings.read().unwrap().profiles.iter().find(|p| p.id == id).map(|p| p.name.clone());
            if id.is_empty() && crate::profiles::active(&st).is_none() {
                return Err("no profile is active".into());
            }
            if !id.is_empty() && name.is_none() {
                return Err("unknown profile: see overview".into());
            }
            ("switch", json!({ "id": id, "name": name }), "Preview shown, waiting for the user: end with one short sentence.".to_string())
        }
        "propose_rule" => ("rule", json!({ "summary": input["summary"], "rule": crate::rules::draft(&st, input)? }), "Draft shown, waiting for the user: end with one short sentence.".into()),
        "propose_profile" => {
            let (p, refused) = crate::profiles::draft(&st.last.read().unwrap(), input);
            ("profile", json!({ "summary": input["summary"], "profile": p }), format!("Draft shown, waiting for the user. Names left out (not running, or system): {refused:?}. End with one short sentence."))
        }
        n => return tools::read(&st, n, input),
    };
    let id = st.chat.lock().unwrap().id;
    entry(app, id, &format!("{kind}:{}", stamp()), kind, data, false);
    Ok(json!(said))
}

/// Known actions of a request, with the reason given and whether they wait for a yes; and how many ids are unknown.
fn plan_items(st: &State, access: &str, input: &Value) -> (Vec<Value>, usize) {
    let cfg = st.settings.read().unwrap().ai.clone();
    let (mut seen, mut items, mut unknown) = (HashSet::new(), Vec::new(), 0);
    for it in input["items"].as_array().into_iter().flatten() {
        let id = it["id"].as_str().unwrap_or("");
        if !seen.insert(id.to_string()) {
            continue;
        }
        match tools::offer(st, id) {
            Some(mut o) => {
                o["reason"] = it["reason"].clone();
                o["confirm"] = json!(tools::needs_confirm(&cfg, access, &o["action"]));
                items.push(o);
            }
            None => unknown += 1,
        }
    }
    (items, unknown)
}

/// Runs what the access allows, then waits for the user's choice for the rest.
fn execute(app: &AppHandle, input: &Value) -> Result<Value, String> {
    let st = app.state::<State>();
    let (items, unknown) = plan_items(&st, &access(&st), input);
    if items.is_empty() {
        return Err(format!("nothing to run: `items` must be an array of {{id, reason}} with ids from the tools ({unknown} unknown ids); list them again"));
    }
    let ids = |confirm: bool| items.iter().filter(|o| o["confirm"] == confirm).filter_map(|o| o["id"].as_str().map(String::from)).collect::<Vec<_>>();
    let (now, ask) = (ids(false), ids(true));
    let id = st.chat.lock().unwrap().id;
    let key = format!("plan:{}", stamp());
    let mut results = Vec::new();
    let show = |results: &[Value], waiting: bool, running: &[String]| {
        entry(app, id, &key, "plan", json!({ "summary": input["summary"], "items": items, "results": results, "waiting": waiting, "running": running }), false);
    };
    let run = |results: &mut Vec<Value>, ids: &[String]| {
        if ids.is_empty() {
            return;
        }
        show(results, false, ids);
        results.extend(tools::run_offers(&st, ids, "ai", |_| Ok(())));
        let _ = app.emit("journal", ());
        let _ = app.emit("settings-changed", ()); // priorities
    };
    run(&mut results, &now);
    if !ask.is_empty() {
        let (tx, rx) = channel();
        let open = with(app, id, |c| { c.plans.insert(key.clone(), tx); c.state = "waiting"; }).is_some();
        show(&results, true, &[]);
        let picked = if open { rx.recv().map(|a| a.ids).unwrap_or_default() } else { vec![] };
        with(app, id, |c| if c.state == "waiting" && c.asks.is_empty() && c.plans.is_empty() { c.state = "working" });
        // only what was shown and asked
        let (yes, no): (Vec<String>, Vec<String>) = ask.into_iter().partition(|i| picked.contains(i));
        run(&mut results, &yes);
        results.extend(no.iter().map(|i| json!({ "id": i, "ok": false, "declined": true, "error": "declined by the user" })));
    }
    show(&results, false, &[]);
    Ok(json!({ "results": results, "unknown_ids": unknown }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_have_unique_names_and_object_schemas() {
        let d = tool_defs();
        let names: HashSet<_> = d.iter().map(|t| t.0).collect();
        assert_eq!(names.len(), d.len());
        assert!(d.iter().all(|t| t.2["type"] == "object"));
        let dir = std::env::temp_dir().join(format!("devres-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let st = State::new(dir.clone());
        // every tool that neither proposes nor acts is a read tool both sides can run
        for (n, _, _) in d.iter().filter(|t| !t.0.starts_with("propose_") && !t.0.starts_with("find_") && t.0 != "execute_actions") {
            assert!(tools::read(&st, n, &json!({})).is_ok(), "{n}");
        }
        let (items, unknown) = plan_items(&st, "full", &json!({ "items": [{ "id": "slow:a" }, { "id": "slow:a" }] }));
        assert_eq!((items.len(), unknown), (0, 1)); // an id nobody offered never runs
        drop(st);
        std::fs::remove_dir_all(dir).ok();
        assert_eq!(human_bytes(3 << 29), "1.5 GB");
        assert_eq!(human_bytes(350 << 20), "350 MB");
    }

    #[test]
    fn asks_according_to_the_access() {
        let ask = |kind, tool: &str, detail: &str| Ask { kind, act: "command", tool: tool.into(), detail: detail.into(), ..Default::default() };
        let rm = ask("permission", "Bash", "rm a");
        let mut allowed = HashSet::new();
        assert!(!granted(&rm, "ask", &allowed) && !granted(&rm, "auto", &allowed) && granted(&rm, "full", &allowed));
        allowed.insert(rule(&rm));
        assert!(granted(&rm, "ask", &allowed) && !granted(&ask("permission", "Bash", "rm b"), "ask", &allowed)); // this exact command only
        assert!(granted(&ask("permission", "mcp__atlas__overview", ""), "ask", &allowed));
        assert!(!granted(&ask("permission", "mcp__atlasx__overview", ""), "ask", &allowed));
        assert!(!granted(&ask("question", "AskUserQuestion", ""), "full", &allowed)); // a question always needs an answer
        let u = uuid();
        assert_eq!((u.len(), &u[14..15], &u[19..20]), (36, "4", "a"));
    }
}
