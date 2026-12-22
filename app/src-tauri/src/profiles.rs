//! Usage profiles (gaming, work, chill…): what to close, stop, launch and prioritize when the user switches.
//! `plan` lists the steps for the preview, `run` executes the chosen ones by key: the UI never sends an action.
//! What a profile stopped is remembered (database), and offered again when leaving it.

use crate::collector::State;
use crate::{history, tools, winsys, wsl};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

type R<T> = Result<T, String>;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Launch {
    /// Start menu app (apps::SHELL…), program, shortcut (.lnk) or link (steam://…)
    pub path: String,
    /// shown name, and process of a Start menu app when known (apps.rs)
    pub name: String,
    pub process: String,
    pub args: String,
    /// close it when the profile is left
    pub close: bool,
}

impl Launch {
    /// Its process, to tell whether it runs and to close it; "" = unknown.
    fn process(&self) -> String {
        if !self.process.is_empty() {
            self.process.to_lowercase()
        } else if self.path.starts_with(crate::apps::SHELL) || self.path.contains("://") {
            String::new()
        } else {
            stem(&self.path)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Command {
    pub name: String,
    pub line: String,
    /// run when leaving the profile instead of when entering it
    pub leave: bool,
}

/// One container or compose project, by name: ids change when it is created again.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct ContainerRule {
    pub name: String,
    pub project: bool,
    /// stop | pause | start
    pub op: String,
}

/// Look of the app while the profile is active (accent.ts).
#[derive(Serialize, Deserialize, Clone)]
pub struct Style {
    pub accent: [String; 2],
    pub backdrop: String,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// logo chosen in the editor (ICONS in Profiles.tsx)
    pub icon: String,
    /// None = the one of the app
    pub style: Option<Style>,
    /// lowercase names without .exe, closed like a click on their X
    pub quit: Vec<String>,
    pub launch: Vec<Launch>,
    pub containers: Vec<ContainerRule>,
    /// every other running container: keep | stop_idle | stop | pause
    pub docker: String,
    /// keep | stop_idle | stop
    pub wsl: String,
    /// only these distros; empty = the whole VM
    pub distros: Vec<String>,
    pub idle_minutes: i64,
    pub drop_caches: bool,
    pub protect: Vec<String>,
    pub slow: Vec<String>,
    /// written by the user only: neither the AI nor MCP can add or run one
    pub commands: Vec<Command>,
    pub shortcut: String,
    /// tray and shortcut run it without the preview (steps that need a decision are left out)
    pub no_confirm: bool,
}
impl Default for Profile {
    fn default() -> Self {
        Self {
            id: String::new(), name: String::new(), icon: String::new(), style: None, quit: vec![], launch: vec![], containers: vec![], docker: "keep".into(), wsl: "keep".into(),
            distros: vec![], idle_minutes: 30, drop_caches: false, protect: vec![], slow: vec![], commands: vec![], shortcut: String::new(), no_confirm: false,
        }
    }
}

/// Something a profile stopped, and how to bring it back.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Undo {
    App { name: String, path: String },
    Container { engine: String, name: String, op: String },
    DockerDesktop,
    Distro { name: String },
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Saved {
    pub active: String,
    pub since: i64,
    pub stopped: Vec<Undo>,
    /// apps the active profile launched and must close when left
    pub launched: Vec<String>,
}

const KEY: &str = "profile:state";

pub fn load(db: &rusqlite::Connection) -> Saved {
    history::get_scan(db, KEY).and_then(|(_, v)| serde_json::from_value(v).ok()).unwrap_or_default()
}

fn store(st: &State) {
    let v = json!(*st.profile.lock().unwrap());
    if let Err(e) = history::save_scan(&st.db.lock().unwrap(), KEY, &v) {
        crate::applog::write("ERROR", "profile", &format!("state not saved: {e}"));
    }
}

/// The active profile, None when it was deleted since.
pub fn active(st: &State) -> Option<Profile> {
    let id = st.profile.lock().unwrap().active.clone();
    st.settings.read().unwrap().profiles.iter().find(|p| p.id == id).cloned()
}

// ---------- planning ----------

#[derive(Clone, Debug, PartialEq)]
enum Act {
    Quit(String),
    Launch { path: String, args: String, close: Option<String> },
    Container { engine: String, id: String, name: String, op: String },
    DockerDesktop,
    Distro(String),
    Wsl(Vec<String>),
    Cache,
    Command(String),
    Restore(Undo),
}

#[derive(Serialize, Clone, Debug)]
pub struct Step {
    pub key: String,
    /// quit | launch | container_stop | container_pause | container_start | docker_desktop | distro | wsl | cache | command | restore
    pub kind: String,
    pub name: String,
    /// do | ask (the user must decide) | skip (nothing to do)
    pub state: &'static str,
    /// in_use | recent | running | not_running
    pub why: &'static str,
    #[serde(skip)]
    act: Option<Act>,
}

struct Ct {
    engine: String,
    id: String,
    name: String,
    project: String,
    state: String,
    idle: Option<i64>,
}

#[derive(Default)]
struct View {
    apps: Vec<String>,
    containers: Vec<Ct>,
    /// running distros: (name, seconds since its programs last worked, a terminal/editor/agent is open)
    distros: Vec<(String, Option<i64>, bool)>,
}

const VM_DISTRO: &str = "docker-desktop";
/// Linux program families that mean someone is using the distro, even when they wait
const OPEN: &[&str] = &["Shells", "Claude Code", "VS Code Server"];
const SYSTEM: &[&str] = &["WSL (système)", "Système (systemd)", "Atlas", "Docker"];

fn view(st: &State) -> View {
    let snap = st.last.read().unwrap().clone();
    let db = st.db.lock().unwrap();
    let arr = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let s = |v: &Value| v.as_str().unwrap_or("").to_string();
    let mut v = View { apps: arr(&snap["windows"]["groups"]).iter().map(|g| s(&g["name"]).to_lowercase()).collect(), ..Default::default() };
    for e in arr(&snap["docker"]["engines"]) {
        for c in arr(&e["containers"]) {
            v.containers.push(Ct {
                engine: s(&e["id"]), id: s(&c["id"]), name: s(&c["name"]), project: s(&c["project"]), state: s(&c["state"]),
                idle: history::idle_secs(&db, "container", c["id"].as_str().unwrap_or("")),
            });
        }
    }
    for d in arr(&snap["wsl"]["distros"]).iter().filter(|d| d["running"] == true) {
        let name = s(&d["name"]);
        let groups: Vec<String> = arr(&snap["wsl"]["per_distro"]).iter().filter(|p| p["name"] == d["name"]).flat_map(|p| arr(&p["groups"])).map(|g| s(&g["name"])).collect();
        // unknown content (agent failed) counts as in use
        let open = name != VM_DISTRO && (groups.is_empty() || groups.iter().any(|g| OPEN.contains(&g.as_str())));
        let idle = groups.iter().filter(|g| !SYSTEM.contains(&g.as_str())).filter_map(|g| history::idle_secs(&db, "group", &format!("{name}/{g}"))).min();
        v.distros.push((name, idle, open));
    }
    v
}

fn stem(path: &str) -> String {
    let file = path.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase();
    file.strip_suffix(".exe").unwrap_or(&file).to_string()
}

/// Steps to go from `leaving` to `to` (None = no profile).
fn build(to: Option<&Profile>, leaving: Option<&Profile>, saved: &Saved, v: &View) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    let mut add = |key: String, kind: &str, name: String, state: &'static str, why: &'static str, act: Act| {
        out.push(Step { key, kind: kind.into(), name, state, why, act: (state != "skip").then_some(act) });
    };
    let running = |n: &str| v.apps.iter().any(|a| a == n);
    let none = Profile::default();
    let p = to.unwrap_or(&none);

    // leave the previous profile
    for (i, c) in leaving.iter().flat_map(|l| l.commands.iter()).enumerate().filter(|(_, c)| c.leave) {
        add(format!("leave_cmd:{i}"), "command", c.name.clone(), "do", "", Act::Command(c.line.clone()));
    }
    let relaunch: Vec<String> = p.launch.iter().map(Launch::process).collect();
    for n in saved.launched.iter().filter(|n| running(n) && !relaunch.contains(n) && !p.quit.contains(n)) {
        add(format!("close:{n}"), "quit", n.clone(), "do", "", Act::Quit(n.clone()));
    }

    // enter the new one
    for n in p.quit.iter().filter(|n| !winsys::protected_name(n)) {
        let (state, why) = if running(n) { ("do", "") } else { ("skip", "not_running") };
        add(format!("quit:{n}"), "quit", n.clone(), state, why, Act::Quit(n.clone()));
    }
    let limit = p.idle_minutes.max(1) * 60;
    let mut stopped_ct: Vec<&str> = Vec::new();
    for c in &v.containers {
        let rule = p.containers.iter().find(|r| if r.project { r.name == c.project } else { r.name == c.name });
        let op = rule.map(|r| r.op.as_str()).unwrap_or(p.docker.as_str());
        let (kind, op, state, why) = match (op, c.state.as_str()) {
            ("stop", "running" | "paused") => ("container_stop", "stop", "do", ""),
            ("stop_idle", "running") if c.idle.is_some_and(|i| i >= limit) => ("container_stop", "stop", "do", ""),
            ("stop_idle", "running") => ("container_stop", "stop", "ask", "recent"),
            ("pause", "running") => ("container_pause", "pause", "do", ""),
            ("start", "paused") => ("container_start", "unpause", "do", ""),
            ("start", s) if s != "running" => ("container_start", "start", "do", ""),
            _ => continue,
        };
        if kind != "container_start" {
            stopped_ct.push(&c.name);
        }
        add(format!("ct:{}", c.id), kind, c.name.clone(), state, why, Act::Container { engine: c.engine.clone(), id: c.id.clone(), name: c.name.clone(), op: op.into() });
    }
    let mut wsl_stops: Vec<&str> = Vec::new();
    if p.wsl != "keep" {
        let hit: Vec<_> = v.distros.iter().filter(|d| p.distros.is_empty() && d.0 != VM_DISTRO || p.distros.contains(&d.0)).collect();
        let judge = |d: &(String, Option<i64>, bool)| match d {
            _ if p.wsl == "stop" => ("do", ""),
            (_, _, true) => ("ask", "in_use"),
            (_, Some(i), _) if *i < limit => ("ask", "recent"),
            _ => ("do", ""),
        };
        wsl_stops = hit.iter().map(|d| d.0.as_str()).collect();
        if !p.distros.is_empty() {
            for d in &hit {
                let (state, why) = judge(d);
                add(format!("distro:{}", d.0), "distro", d.0.clone(), state, why, Act::Distro(d.0.clone()));
            }
        } else if !v.distros.is_empty() {
            let (state, why) = hit.iter().map(|d| judge(d)).find(|j| j.0 == "ask").unwrap_or(("do", ""));
            if v.distros.iter().any(|d| d.0 == VM_DISTRO) {
                // Docker Desktop complains when its VM vanishes: close it first
                add("docker_desktop".into(), "docker_desktop", "Docker Desktop".into(), state, why, Act::DockerDesktop);
            }
            let names: Vec<String> = hit.iter().map(|d| d.0.clone()).collect();
            add("wsl".into(), "wsl", names.join(", "), state, why, Act::Wsl(names));
        }
    }
    if p.drop_caches && !v.distros.is_empty() {
        add("cache".into(), "cache", String::new(), "do", "", Act::Cache);
    }

    // what the previous profile stopped, unless this one stops it too
    for (i, u) in saved.stopped.iter().enumerate() {
        let (name, wanted) = match u {
            Undo::App { name, .. } => (name.clone(), !p.quit.contains(name) && !relaunch.contains(name) && !running(name)),
            Undo::Container { name, .. } => (name.clone(), !stopped_ct.contains(&name.as_str()) && !blocks(p, v, name) && !v.containers.iter().any(|c| c.name == *name && c.state == "running")),
            Undo::Distro { name } => (name.clone(), p.wsl == "keep" && !wsl_stops.contains(&name.as_str()) && !v.distros.iter().any(|d| d.0 == *name)),
            Undo::DockerDesktop => ("Docker Desktop".into(), p.wsl == "keep" && !v.distros.iter().any(|d| d.0 == VM_DISTRO)),
        };
        if wanted {
            add(format!("restore:{i}"), "restore", name, "do", "", Act::Restore(u.clone()));
        }
    }

    for (i, l) in p.launch.iter().enumerate().filter(|(_, l)| !l.path.trim().is_empty()) {
        let n = l.process();
        let shown = [&l.name, &n, &l.path].into_iter().find(|s| !s.is_empty()).cloned().unwrap_or_default();
        let (state, why) = if running(&n) { ("skip", "running") } else { ("do", "") };
        add(format!("launch:{i}"), "launch", shown, state, why, Act::Launch { path: l.path.clone(), args: l.args.clone(), close: (l.close && !n.is_empty()).then_some(n) });
    }
    for (i, c) in p.commands.iter().enumerate().filter(|(_, c)| !c.leave && !c.line.trim().is_empty()) {
        add(format!("cmd:{i}"), "command", c.name.clone(), "do", "", Act::Command(c.line.clone()));
    }
    out
}

/// The profile wants this container down, even if it is already.
fn blocks(p: &Profile, v: &View, name: &str) -> bool {
    let project = v.containers.iter().find(|c| c.name == name).map(|c| c.project.as_str()).unwrap_or("");
    let rule = p.containers.iter().find(|r| if r.project { r.name == project } else { r.name == name });
    rule.map(|r| r.op != "start").unwrap_or(p.docker != "keep") || p.wsl != "keep"
}

fn steps(st: &State, id: &str) -> R<Vec<Step>> {
    let to = if id.is_empty() {
        None
    } else {
        Some(st.settings.read().unwrap().profiles.iter().find(|p| p.id == id).cloned().ok_or("unknown profile")?)
    };
    let saved = st.profile.lock().unwrap().clone();
    // choosing the active profile again applies it again, without leaving it
    let leaving = active(st).filter(|l| l.id != id);
    let saved_view = if leaving.is_none() && !id.is_empty() { Saved { launched: vec![], ..saved } } else { saved };
    Ok(build(to.as_ref(), leaving.as_ref(), &saved_view, &view(st)))
}

pub fn plan(st: &State, id: &str) -> R<Vec<Step>> {
    steps(st, id)
}

// ---------- running ----------

fn launch(path: &str, args: &str) -> R<()> {
    use std::os::windows::process::CommandExt;
    let path = path.trim().trim_matches('"');
    let link = path.contains("://") || path.starts_with(crate::apps::SHELL);
    if path.contains('"') || !(link || std::path::Path::new(path).is_absolute() && std::path::Path::new(path).exists()) {
        return Err(format!("not found: {path}"));
    }
    // "start" detaches the app from DevRes, and opens shortcuts and links too
    let dir = std::path::Path::new(path).parent().filter(|d| !link && d.is_dir());
    let mut c = crate::util::cmd("cmd.exe");
    if let Some(d) = dir {
        c.current_dir(d);
    }
    let s = c.raw_arg(format!("/d /s /c \"start \"\" \"{path}\" {args}\"")).status().map_err(|e| e.to_string())?;
    if s.success() { Ok(()) } else { Err(format!("could not start {path}")) }
}

const COMMAND_LIMIT: Duration = Duration::from_secs(60);

/// Runs a command line of the user, with their normal rights. The end of its output goes to the DevRes log.
fn command(line: &str, limit: Duration) -> R<()> {
    use std::os::windows::process::CommandExt;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let log = std::env::temp_dir().join(format!("devres-cmd-{}-{}.txt", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
    let out = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let r = (|| {
        let mut child = crate::util::cmd("cmd.exe")
            .raw_arg(format!("/d /s /c \"{line}\""))
            .stdin(std::process::Stdio::null())
            .stdout(out)
            .stderr(err)
            .spawn()
            .map_err(|e| e.to_string())?;
        let start = Instant::now();
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(s) if s.success() => return Ok(()),
                Some(s) => return Err(format!("exit code {}", s.code().unwrap_or(-1))),
                None if start.elapsed() > limit => {
                    let _ = crate::util::run("taskkill.exe", &["/T", "/F", "/PID", &child.id().to_string()]);
                    let _ = child.wait();
                    return Err(format!("stopped after {} s", limit.as_secs()));
                }
                None => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    })();
    let text = std::fs::read(&log).map(|b| crate::util::decode(&b)).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let tail: String = text.trim().chars().rev().take(1000).collect::<Vec<_>>().into_iter().rev().collect();
    crate::applog::write(if r.is_ok() { "INFO" } else { "ERROR" }, "profile", &format!("command: {:?} {}", r, crate::util::mask_cmd(&tail)));
    r
}

fn docker_desktop(op: &str) -> R<()> {
    crate::util::run("docker.exe", &["desktop", op]).map(|_| ())
}

fn remember(st: &State, u: Undo) {
    let mut s = st.profile.lock().unwrap();
    if !s.stopped.contains(&u) {
        s.stopped.push(u);
    }
}

fn exec(st: &State, a: &Act) -> R<()> {
    match a {
        Act::Quit(name) => {
            let path = winsys::close(name)?;
            if st.profile.lock().unwrap().launched.contains(name) {
                st.profile.lock().unwrap().launched.retain(|n| n != name); // ours: not something to bring back
            } else if let Some(path) = path {
                remember(st, Undo::App { name: name.clone(), path });
            }
            Ok(())
        }
        Act::Launch { path, args, close } => {
            launch(path, args)?;
            if let Some(n) = close {
                st.profile.lock().unwrap().launched.push(n.clone());
            }
            Ok(())
        }
        Act::Container { engine, id, name, op } => {
            tools::docker_action(st, engine, "container", id, op)?;
            match op.as_str() {
                "stop" => remember(st, Undo::Container { engine: engine.clone(), name: name.clone(), op: "start".into() }),
                "pause" => remember(st, Undo::Container { engine: engine.clone(), name: name.clone(), op: "unpause".into() }),
                _ => {}
            }
            Ok(())
        }
        Act::DockerDesktop => {
            docker_desktop("stop")?;
            remember(st, Undo::DockerDesktop);
            Ok(())
        }
        Act::Distro(name) => {
            st.pool.retain(&[]);
            wsl::terminate(name)?;
            remember(st, Undo::Distro { name: name.clone() });
            Ok(())
        }
        Act::Wsl(names) => {
            st.pool.retain(&[]);
            wsl::shutdown()?;
            names.iter().for_each(|n| remember(st, Undo::Distro { name: n.clone() }));
            Ok(())
        }
        Act::Cache => tools::drop_caches(st, 3),
        Act::Command(line) => command(line, COMMAND_LIMIT),
        Act::Restore(u) => {
            match u {
                Undo::App { path, .. } => launch(path, "")?,
                Undo::DockerDesktop => docker_desktop("start")?,
                Undo::Distro { name } => {
                    wsl::validate(name)?;
                    crate::util::run("wsl.exe", &["-d", name, "--exec", "/bin/true"])?;
                }
                Undo::Container { engine, name, op } => {
                    // its engine may still be starting
                    let start = Instant::now();
                    while let Err(e) = tools::docker_action(st, engine, "container", name, op) {
                        if start.elapsed() > Duration::from_secs(30) {
                            return Err(e);
                        }
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
            st.profile.lock().unwrap().stopped.retain(|x| x != u);
            Ok(())
        }
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Switches to profile `id` ("" = none). `keys`: the steps the user kept; None = no preview, so only what needs no decision runs.
pub fn run(st: &State, id: &str, keys: Option<&[String]>) -> R<Value> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        return Err("a profile change is already running".into());
    }
    let r = switch(st, id, keys);
    RUNNING.store(false, Ordering::SeqCst);
    st.wake();
    r
}

fn switch(st: &State, id: &str, keys: Option<&[String]>) -> R<Value> {
    let steps = steps(st, id)?;
    let before = winsys::memory(None).available;
    let mut results = Vec::new();
    let mut wsl_down = false;
    for s in &steps {
        let Some(act) = &s.act else { continue };
        let chosen = match keys {
            Some(k) => k.contains(&s.key),
            None => s.state == "do" && s.kind != "restore",
        };
        if !chosen {
            match (act, keys) {
                // unticked in the preview: the user does not want it back
                (Act::Restore(u), Some(_)) => st.profile.lock().unwrap().stopped.retain(|x| x != u),
                (Act::Restore(_), None) => {}
                _ if s.state == "ask" => results.push(json!({ "kind": s.kind, "name": s.name, "ok": null, "why": s.why })),
                _ => {}
            }
            continue;
        }
        if wsl_down && *act == Act::Cache {
            continue;
        }
        let r = exec(st, act);
        wsl_down |= r.is_ok() && matches!(act, Act::Wsl(_));
        if let Err(e) = &r {
            crate::applog::write("WARN", "profile", &format!("{} {}: {e}", s.kind, s.name));
        }
        results.push(json!({ "kind": s.kind, "name": s.name, "ok": r.is_ok(), "error": r.err() }));
        store(st); // after each step: a crash must not lose what was stopped
    }
    {
        let mut p = st.profile.lock().unwrap();
        if p.active != id {
            // apps launched by the profile just left, and not closed, are now the user's
            let kept: Vec<String> = steps.iter().filter_map(|s| match &s.act { Some(Act::Launch { close, .. }) => close.clone(), _ => None }).collect();
            p.launched.retain(|n| kept.contains(n));
            p.active = id.to_string();
        }
        p.since = history::now();
    }
    store(st);
    let freed = winsys::memory(None).available.saturating_sub(before);
    Ok(json!({ "results": results, "freed": freed }))
}

pub fn state(st: &State) -> Value {
    json!({ "saved": *st.profile.lock().unwrap(), "shortcuts": *st.shortcut_errors.lock().unwrap() })
}

// ---------- tray and shortcuts ----------

/// Tray menu entry or shortcut: runs at once when the profile allows it, else opens the preview in the window.
pub fn trigger(app: &AppHandle, id: String) {
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<State>();
        let s = st.settings.read().unwrap().clone();
        let p = if id.is_empty() { active(&st) } else { s.profiles.iter().find(|p| p.id == id).cloned() };
        let Some(p) = p else { return };
        if !p.no_confirm {
            *st.pending_profile.lock().unwrap() = Some(id.clone());
            let h = app.clone();
            let _ = app.run_on_main_thread(move || crate::show(&h));
            let _ = app.emit("profile-ask", ());
            return;
        }
        let fr = s.language != "en";
        let mut target = "profiles".to_string();
        let body = match run(&st, &id, None) {
            Ok(v) => {
                let l = v["results"].as_array().cloned().unwrap_or_default();
                let count = |x: Value| l.iter().filter(|r| r["ok"] == x).count();
                let (ok, ko, ask) = (count(json!(true)), count(json!(false)), count(Value::Null));
                if ask > 0 {
                    target = format!("profile:{id}"); // the preview, where the rest is decided
                }
                if fr { format!("{ok} action(s) faite(s), {ko} en échec, {ask} à décider dans Atlas") } else { format!("{ok} action(s) done, {ko} failed, {ask} to decide in Atlas") }
            }
            Err(e) => e,
        };
        let title = match (id.is_empty(), fr) {
            (false, true) => format!("Profil {} activé", p.name),
            (false, false) => format!("Profile {} on", p.name),
            (true, true) => format!("Profil {} quitté", p.name),
            (true, false) => format!("Profile {} off", p.name),
        };
        crate::notify::show(&app, &title, &body, target);
        refresh(&app);
    });
}

/// Rebuilds the tray menu and the global shortcuts from the settings.
pub fn refresh(app: &AppHandle) {
    let h = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(e) = menu(&h) {
            crate::applog::write("WARN", "profile", &format!("tray menu: {e}"));
        }
        shortcuts(&h);
    });
    let _ = app.emit("profile-changed", ());
}

fn menu(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
    let st = app.state::<State>();
    let s = st.settings.read().unwrap().clone();
    let fr = s.language != "en";
    let current = active(&st).map(|p| p.id);
    let m = Menu::new(app)?;
    m.append(&MenuItem::with_id(app, "open", if fr { "Ouvrir Atlas" } else { "Open Atlas" }, true, None::<&str>)?)?;
    if !s.profiles.is_empty() {
        m.append(&PredefinedMenuItem::separator(app)?)?;
        for p in &s.profiles {
            m.append(&CheckMenuItem::with_id(app, format!("profile:{}", p.id), &p.name, true, current.as_ref() == Some(&p.id), None::<&str>)?)?;
        }
        if current.is_some() {
            m.append(&MenuItem::with_id(app, "profile:", if fr { "Quitter le profil" } else { "Leave the profile" }, true, None::<&str>)?)?;
        }
        m.append(&PredefinedMenuItem::separator(app)?)?;
    }
    m.append(&MenuItem::with_id(app, "quit", if fr { "Quitter" } else { "Quit" }, true, None::<&str>)?)?;
    if let Some(t) = app.tray_by_id("main") {
        t.set_menu(Some(m))?;
    }
    Ok(())
}

fn shortcuts(app: &AppHandle) {
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
    let st = app.state::<State>();
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let mut errors = std::collections::HashMap::new();
    for p in st.settings.read().unwrap().profiles.iter().filter(|p| !p.shortcut.is_empty()) {
        let id = p.id.clone();
        if let Err(e) = gs.on_shortcut(p.shortcut.as_str(), move |app, _, e| {
            if e.state == ShortcutState::Pressed {
                trigger(app, id.clone());
            }
        }) {
            errors.insert(p.id.clone(), e.to_string());
        }
    }
    *st.shortcut_errors.lock().unwrap() = errors;
}

// ---------- AI draft ----------

/// A profile drafted by the assistant. Only names of apps that run now and simple switches get in: no program to launch,
/// no command. Nothing is saved: the user opens it in the editor.
pub fn draft(snap: &Value, input: &Value) -> (Profile, Vec<String>) {
    let known: Vec<String> = snap["windows"]["groups"].as_array().into_iter().flatten().filter_map(|g| g["name"].as_str()).map(str::to_lowercase).collect();
    let mut refused = Vec::new();
    let mut names = |k: &str| -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        for n in input[k].as_array().into_iter().flatten().filter_map(|n| n.as_str()).map(stem) {
            if winsys::protected_name(&n) || !known.contains(&n) {
                refused.push(n);
            } else if !v.contains(&n) {
                v.push(n);
            }
        }
        v
    };
    let (quit, protect, slow) = (names("quit"), names("protect"), names("slow"));
    let one = |k: &str, ok: &[&str]| input[k].as_str().filter(|v| ok.contains(v)).unwrap_or("keep").to_string();
    let p = Profile {
        name: input["name"].as_str().unwrap_or("").chars().take(40).collect(),
        docker: one("docker", &["stop_idle", "stop", "pause"]),
        wsl: one("wsl", &["stop_idle", "stop"]),
        idle_minutes: input["idle_minutes"].as_i64().unwrap_or(30).clamp(1, 240),
        drop_caches: input["drop_caches"] == true,
        quit, protect, slow,
        ..Default::default()
    };
    (p, refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ct(name: &str, state: &str, idle: i64) -> Ct {
        Ct { engine: "e".into(), id: format!("id-{name}"), name: name.into(), project: "shop".into(), state: state.into(), idle: Some(idle) }
    }
    fn game() -> Profile {
        Profile { id: "g".into(), quit: vec!["slack".into(), "teams".into(), "explorer".into()], docker: "stop_idle".into(), wsl: "stop_idle".into(), drop_caches: true, ..Default::default() }
    }
    fn states(s: &[Step]) -> Vec<(&str, &str)> {
        s.iter().map(|s| (s.key.as_str(), s.state)).collect()
    }

    #[test]
    fn asks_before_stopping_what_is_used() {
        let mut v = View { apps: vec!["slack".into()], containers: vec![ct("db", "running", 7200), ct("web", "running", 60), ct("old", "exited", 0)], distros: vec![("Ubuntu".into(), Some(9000), false)] };
        let s = build(Some(&game()), None, &Saved::default(), &v);
        // explorer is protected: never even listed
        assert_eq!(states(&s), [("quit:slack", "do"), ("quit:teams", "skip"), ("ct:id-db", "do"), ("ct:id-web", "ask"), ("wsl", "do"), ("cache", "do")]);
        v.distros[0].2 = true; // an agent or a terminal is open
        let s = build(Some(&game()), None, &Saved::default(), &v);
        assert_eq!(s.iter().find(|s| s.key == "wsl").map(|s| (s.state, s.why)), Some(("ask", "in_use")));
        v.distros[0] = ("Ubuntu".into(), Some(60), false);
        v.distros.push((VM_DISTRO.into(), None, false));
        let s = build(Some(&game()), None, &Saved::default(), &v);
        assert_eq!(s.iter().filter(|s| s.why == "recent" && s.kind != "container_stop").map(|s| s.key.as_str()).collect::<Vec<_>>(), ["docker_desktop", "wsl"]);
    }

    #[test]
    fn rules_by_container_win_over_the_general_one() {
        let mut p = Profile { docker: "stop".into(), ..Default::default() };
        p.containers = vec![ContainerRule { name: "db".into(), project: false, op: "pause".into() }, ContainerRule { name: "off".into(), project: false, op: "start".into() }];
        let v = View { containers: vec![ct("db", "running", 0), ct("web", "running", 0), ct("off", "exited", 0)], ..Default::default() };
        let s = build(Some(&p), None, &Saved::default(), &v);
        assert_eq!(s.iter().map(|s| s.kind.as_str()).collect::<Vec<_>>(), ["container_pause", "container_stop", "container_start"]);
    }

    #[test]
    fn leaving_closes_ours_and_offers_the_rest_back() {
        let from = Profile { id: "g".into(), commands: vec![Command { name: "bye".into(), line: "x".into(), leave: true }, Command { name: "hi".into(), line: "y".into(), leave: false }], ..Default::default() };
        let app = |n: &str| Undo::App { name: n.into(), path: format!("C:\\{n}.exe") };
        let saved = Saved { active: "g".into(), stopped: vec![app("slack"), app("notes"), Undo::Distro { name: "Ubuntu".into() }], launched: vec!["calc".into()], ..Default::default() };
        let v = View { apps: vec!["calc".into(), "notes".into()], ..Default::default() };
        let s = build(None, Some(&from), &saved, &v);
        assert_eq!(states(&s), [("leave_cmd:0", "do"), ("close:calc", "do"), ("restore:0", "do"), ("restore:2", "do")]); // notes runs again already
        // the next profile also wants slack and WSL down
        let s = build(Some(&game()), Some(&from), &saved, &v);
        assert!(!s.iter().any(|s| s.kind == "restore"));
    }

    #[test]
    fn ai_drafts_hold_no_command_and_no_unknown_app() {
        let snap = json!({ "windows": { "groups": [{ "name": "Slack" }, { "name": "svchost" }, { "name": "Discord" }] } });
        let (p, refused) = draft(&snap, &json!({
            "name": "Jeu", "quit": ["Slack.exe", "svchost", "ghost"], "protect": ["discord"], "wsl": "stop_idle", "docker": "rm -rf",
            "commands": [{ "name": "x", "line": "calc" }], "launch": [{ "path": "C:\\x.exe" }], "no_confirm": true,
        }));
        assert_eq!((p.quit, p.protect), (vec!["slack".to_string()], vec!["discord".to_string()]));
        assert_eq!((p.wsl.as_str(), p.docker.as_str(), p.no_confirm), ("stop_idle", "keep", false));
        assert!(p.commands.is_empty() && p.launch.is_empty());
        assert_eq!(refused, ["svchost", "ghost"]);
    }

    #[test]
    fn commands_report_failure_and_time_out() {
        assert!(command("exit 0", COMMAND_LIMIT).is_ok());
        assert_eq!(command("exit 3", COMMAND_LIMIT).unwrap_err(), "exit code 3");
        let t = Instant::now();
        assert!(command("ping -n 30 127.0.0.1", Duration::from_secs(1)).unwrap_err().contains("stopped"));
        assert!(t.elapsed() < Duration::from_secs(10));
        assert!(launch("C:\\nope\\missing.exe", "").is_err());
        assert_eq!(stem("C:\\Program Files\\App\\My.App.EXE"), "my.app");
    }
}
