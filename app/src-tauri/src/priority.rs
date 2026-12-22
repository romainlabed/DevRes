//! CPU priority rules: protected apps always go first (high), slowed ones give way (below normal) while the CPU is saturated.
//! Windows has no working "reserve n %" for a normal app: see docs/cpu-priority.md. No admin rights needed.
//! Every process changed is written to priority.json, so its own priority comes back even after a crash.

use crate::collector::State;
use crate::winsys::protected_name;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tauri::{AppHandle, Manager};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;

const EVERY: Duration = Duration::from_secs(5);
/// Saturated above ON % for ON_SECS, calm again below OFF % for OFF_SECS.
const ON: f32 = 85.0;
const ON_SECS: u64 = 10;
const OFF: f32 = 60.0;
const OFF_SECS: u64 = 30;

const NORMAL: u32 = NORMAL_PRIORITY_CLASS.0;
const HIGH: u32 = HIGH_PRIORITY_CLASS.0;
const LOW: u32 = BELOW_NORMAL_PRIORITY_CLASS.0;

fn get(pid: u32) -> Option<u32> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let c = GetPriorityClass(h);
        let _ = CloseHandle(h);
        (c != 0).then_some(c)
    }
}

fn set(pid: u32, class: u32) -> bool {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) else { return false };
        let ok = SetPriorityClass(h, PROCESS_CREATION_FLAGS(class)).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

/// Is the CPU saturated? With a delay both ways, so a short peak changes nothing.
#[derive(Default)]
struct Saturation {
    on: bool,
    /// how long the load has been past the limit that would flip `on`
    secs: u64,
}

impl Saturation {
    fn step(&mut self, load: f32, dt: u64) -> bool {
        let past = if self.on { load < OFF } else { load > ON };
        self.secs = if past { self.secs + dt } else { 0 };
        if self.secs >= if self.on { OFF_SECS } else { ON_SECS } {
            self.on = !self.on;
            self.secs = 0;
        }
        self.on
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct Changed {
    pid: u32,
    /// start time: tells a reused pid apart
    start: u64,
    /// priority class to give back
    orig: u32,
    class: u32,
}

#[derive(Default)]
pub struct Priority {
    changed: HashMap<u32, Changed>,
    sat: Saturation,
    /// apps Windows refused to touch
    denied: BTreeSet<String>,
    slowing: bool,
}

struct Proc {
    pid: u32,
    parent: Option<u32>,
    start: u64,
    name: String,
}

fn list(sys: &mut System) -> Vec<Proc> {
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    sys.processes()
        .iter()
        .map(|(pid, p)| Proc {
            pid: pid.as_u32(),
            parent: p.parent().map(Pid::as_u32),
            start: p.start_time(),
            name: p.name().to_string_lossy().to_lowercase().trim_end_matches(".exe").to_string(),
        })
        .collect()
}

/// pid → class wanted. A slowed app takes the processes it starts with it (cargo → rustc → link), a protected one does not.
fn wanted(procs: &[Proc], protect: &[String], slow: &[String]) -> HashMap<u32, u32> {
    let by: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let slowed = |p: &Proc| {
        let mut p = p;
        for _ in 0..32 {
            if slow.contains(&p.name) {
                return true;
            }
            // a parent younger than its child is a reused pid
            match p.parent.and_then(|q| by.get(&q)).filter(|q| q.pid != p.pid && q.start <= p.start) {
                Some(q) => p = q,
                None => return false,
            }
        }
        false
    };
    procs
        .iter()
        .filter(|p| !protected_name(&p.name))
        .filter_map(|p| {
            if protect.contains(&p.name) {
                Some((p.pid, HIGH))
            } else if slowed(p) {
                Some((p.pid, LOW))
            } else {
                None
            }
        })
        .collect()
}

fn file(dir: &Path) -> PathBuf {
    dir.join("priority.json")
}

fn save(dir: &Path, changed: &HashMap<u32, Changed>) {
    let r = if changed.is_empty() {
        std::fs::remove_file(file(dir))
    } else {
        std::fs::write(file(dir), json!(changed.values().collect::<Vec<_>>()).to_string())
    };
    if let Err(e) = r.or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) {
        crate::applog::write("WARN", "priority", &format!("priority.json: {e}"));
    }
}

/// Gives a process its own priority back, unless it exited or changed its priority itself since.
fn give_back(c: &Changed, procs: &[Proc]) {
    if procs.iter().any(|p| p.pid == c.pid && p.start == c.start) && get(c.pid) == Some(c.class) {
        set(c.pid, c.orig);
    }
}

impl Priority {
    /// Sets what is wanted, gives back the rest. Returns true when the list of changed processes moved.
    fn apply(&mut self, procs: &[Proc], want: &HashMap<u32, u32>) -> bool {
        let before = self.changed.clone();
        self.changed.retain(|pid, c| {
            let keep = want.get(pid) == Some(&c.class) && procs.iter().any(|p| p.pid == *pid && p.start == c.start);
            if !keep {
                give_back(c, procs);
            }
            keep
        });
        self.denied.clear();
        for p in procs {
            let Some(&class) = want.get(&p.pid) else { continue };
            let now = get(p.pid);
            if now == Some(class) && self.changed.contains_key(&p.pid) {
                continue;
            }
            let orig = match (self.changed.get(&p.pid), now) {
                (Some(c), _) => c.orig,
                // started by a slowed process: it inherited "below normal", which is not its own
                (None, Some(LOW)) if class == LOW => p.parent.and_then(|q| self.changed.get(&q).or(before.get(&q))).map_or(LOW, |_| NORMAL),
                (None, Some(c)) => c,
                (None, None) => {
                    self.denied.insert(p.name.clone());
                    continue;
                }
            };
            if now == Some(REALTIME_PRIORITY_CLASS.0) || class == LOW && now == Some(IDLE_PRIORITY_CLASS.0) {
                continue; // already further than what we would set
            }
            if now == Some(class) || set(p.pid, class) {
                self.changed.insert(p.pid, Changed { pid: p.pid, start: p.start, orig, class });
            } else {
                self.denied.insert(p.name.clone());
            }
        }
        self.changed != before
    }

    /// For the UI (snapshot).
    pub fn status(&self) -> Value {
        json!({ "slowing": self.slowing, "changed": self.changed.len(), "denied": self.denied })
    }
}

/// Everything back as it was: DevRes quits.
pub fn restore(st: &State) {
    let mut p = st.priority.lock().unwrap();
    if p.changed.is_empty() {
        return;
    }
    let procs = list(&mut System::new());
    p.apply(&procs, &HashMap::new());
    save(&st.dir, &p.changed);
}

/// Processes left changed by a DevRes that crashed.
fn recover(dir: &Path) {
    let Ok(text) = std::fs::read_to_string(file(dir)) else { return };
    let left: Vec<Changed> = serde_json::from_str(&text).unwrap_or_default();
    let procs = list(&mut System::new());
    left.iter().for_each(|c| give_back(c, &procs));
    save(dir, &HashMap::new());
}

pub fn run(app: AppHandle) {
    std::thread::spawn(move || {
        let st = app.state::<State>();
        recover(&st.dir);
        let mut sys = System::new();
        loop {
            let (protect, slow) = {
                let profile = crate::profiles::active(&st).unwrap_or_default();
                let s = st.settings.read().unwrap();
                ([s.cpu.protect.clone(), profile.protect].concat(), [s.cpu.slow.clone(), profile.slow].concat())
            };
            let mut p = st.priority.lock().unwrap();
            if !protect.is_empty() || !slow.is_empty() || !p.changed.is_empty() {
                sys.refresh_cpu_usage();
                let sat = p.sat.step(sys.global_cpu_usage(), EVERY.as_secs());
                p.slowing = sat && !slow.is_empty();
                let procs = list(&mut sys);
                let want = wanted(&procs, &protect, if sat { &slow } else { &[] });
                if p.apply(&procs, &want) {
                    save(&st.dir, &p.changed);
                }
            }
            drop(p);
            std::thread::sleep(EVERY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturation_waits_both_ways() {
        let mut s = Saturation::default();
        assert!(!s.step(95.0, 5));
        assert!(!s.step(50.0, 5)); // a short peak
        assert!(!s.step(95.0, 5));
        assert!(s.step(95.0, 5));
        assert!(s.step(70.0, 60)); // between the limits: unchanged
        assert!(s.step(20.0, 25));
        assert!(!s.step(20.0, 5));
    }

    fn proc(pid: u32, parent: u32, name: &str) -> Proc {
        Proc { pid, parent: Some(parent), start: pid as u64, name: name.into() }
    }

    #[test]
    fn slowed_apps_take_their_children() {
        let procs = [proc(1, 0, "explorer"), proc(2, 1, "discord"), proc(3, 1, "cargo"), proc(4, 3, "rustc"), proc(5, 4, "discord"), proc(6, 1, "notes"), proc(7, 3, "conhost")];
        let w = wanted(&procs, &["discord".into()], &["cargo".into()]);
        assert_eq!(w, HashMap::from([(2, HIGH), (3, LOW), (4, LOW), (5, HIGH)])); // conhost is a protected name
        assert!(wanted(&procs, &["svchost".into(), "explorer".into()], &[]).is_empty());
    }

    #[test]
    fn changes_a_real_process_and_gives_it_back() {
        let dir = std::env::temp_dir().join(format!("devres-prio-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut child = crate::util::cmd("ping.exe").args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let pid = child.id();
        let mut sys = System::new();
        let procs = list(&mut sys);
        let own = get(pid).unwrap();
        let mut p = Priority::default();
        assert!(p.apply(&procs, &HashMap::from([(pid, HIGH)])));
        assert_eq!(get(pid), Some(HIGH));
        assert!(!p.apply(&procs, &HashMap::from([(pid, HIGH)]))); // nothing new
        p.apply(&procs, &HashMap::from([(pid, LOW)]));
        assert_eq!(get(pid), Some(LOW));
        save(&dir, &p.changed);
        recover(&dir); // as after a crash
        assert_eq!(get(pid), Some(own));
        assert!(!file(&dir).exists());
        child.kill().unwrap();
        std::fs::remove_dir_all(dir).ok();
    }
}
