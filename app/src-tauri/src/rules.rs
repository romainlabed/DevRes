//! Automatic tasks: "when RAM stays above 80 % for 5 min, clear the WSL cache". They run in DevRes, without the AI.
//! A rule only does something that comes back on its own (cache), or tells the user: a profile still opens its preview.

use crate::collector::State;
use crate::{history, notify, profiles, tools};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use tauri::{AppHandle, Emitter, Manager};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub enabled: bool,
    /// ram (% of the PC) | cpu (% of the PC) | wsl_cache (GB)
    pub metric: String,
    pub above: f64,
    pub minutes: i64,
    /// notify | drop_caches | profile
    pub action: String,
    /// profile id, for the action of that name
    pub profile: String,
}
impl Default for Rule {
    fn default() -> Self {
        Self { id: String::new(), enabled: true, metric: "ram".into(), above: 80.0, minutes: 5, action: "notify".into(), profile: String::new() }
    }
}

/// A rule waits this long before it runs again.
const PAUSE: i64 = 1800;
/// No measure for this long (PC asleep): the wait starts over.
const GAP: i64 = 900;

struct Over {
    since: i64,
    last: i64,
    fired: bool,
}

#[derive(Default)]
pub struct Watch {
    over: HashMap<String, Over>,
    ran: HashMap<String, i64>,
}

impl Watch {
    /// Rules to run now. Each runs once, then waits for the value to come back under its limit.
    fn due(&mut self, rules: &[Rule], value: impl Fn(&str) -> Option<f64>, now: i64) -> Vec<Rule> {
        let on = |r: &&Rule| r.enabled && value(&r.metric).is_some_and(|v| v > r.above);
        self.over.retain(|id, o| now - o.last <= GAP && rules.iter().filter(on).any(|r| r.id == *id));
        let mut out = Vec::new();
        for r in rules.iter().filter(on) {
            let o = self.over.entry(r.id.clone()).or_insert(Over { since: now, last: now, fired: false });
            o.last = now;
            if !o.fired && now - o.since >= r.minutes * 60 && self.ran.get(&r.id).is_none_or(|t| now - t >= PAUSE) {
                o.fired = true;
                self.ran.insert(r.id.clone(), now);
                out.push(r.clone());
            }
        }
        out
    }
}

fn value(snap: &Value, metric: &str) -> Option<f64> {
    match metric {
        "ram" => {
            let m = &snap["windows"]["mem"];
            Some(m["used"].as_f64()? / m["total"].as_f64().filter(|t| *t > 0.0)? * 100.0)
        }
        "cpu" => snap["windows"]["cpu"]["total"].as_f64(),
        "wsl_cache" => snap["wsl"]["vm"]["cache"].as_f64().map(|b| b / 1_073_741_824.0),
        _ => None,
    }
}

/// After each collection.
pub fn check(app: &AppHandle, st: &State, snap: &Value) {
    let rules = st.settings.read().unwrap().rules.clone();
    for r in st.rules.lock().unwrap().due(&rules, |m| value(snap, m), history::now()) {
        let (app, now) = (app.clone(), value(snap, &r.metric).unwrap_or(0.0));
        std::thread::spawn(move || run(&app, &r, now));
    }
}

fn run(app: &AppHandle, r: &Rule, now: f64) {
    let st = app.state::<State>();
    let (fr, profile) = {
        let s = st.settings.read().unwrap();
        (s.language != "en", s.profiles.iter().find(|p| p.id == r.profile).cloned())
    };
    let title = match (r.metric.as_str(), fr) {
        ("cpu", true) => format!("Processeur à {now:.0} %"),
        ("cpu", false) => format!("Processor at {now:.0}%"),
        ("wsl_cache", true) => format!("Cache WSL : {now:.1} Go"),
        ("wsl_cache", false) => format!("WSL cache: {now:.1} GB"),
        (_, true) => format!("RAM à {now:.0} %"),
        (_, false) => format!("RAM at {now:.0}%"),
    };
    let page = if r.metric == "cpu" { "cpu" } else { "memory" };
    let say = |body: String, target: String| notify::show(app, &title, &body, target);
    match (r.action.as_str(), profile) {
        ("drop_caches", _) => {
            let cache = st.last.read().unwrap()["wsl"]["vm"]["cache"].as_u64().unwrap_or(0);
            if cache < 512 << 20 {
                return say(if fr { "Le cache WSL est déjà presque vide. Cliquez pour voir ce qui utilise le PC.".into() } else { "The WSL cache is already almost empty. Click to see what uses the PC.".into() }, page.into());
            }
            match tools::drop_caches(&st, 3) {
                Ok(()) => {
                    let _ = history::add_cleanup(&st.db.lock().unwrap(), "wsl_cache", "Cache disque WSL", cache, "auto");
                    let _ = app.emit("journal", ());
                    st.wake();
                    let gb = cache as f64 / 1_073_741_824.0;
                    say(if fr { format!("Cache WSL vidé : jusqu'à {gb:.1} Go rendus") } else { format!("WSL cache cleared: up to {gb:.1} GB given back") }, page.into());
                }
                Err(e) => crate::applog::write("WARN", "rules", &format!("drop_caches: {e}")),
            }
        }
        ("profile", Some(p)) => {
            if profiles::active(&st).is_some_and(|a| a.id == p.id) {
                return;
            }
            if p.no_confirm {
                return profiles::trigger(app, p.id);
            }
            say(if fr { format!("Cliquez pour activer le profil {}", p.name) } else { format!("Click to switch to the profile {}", p.name) }, format!("profile:{}", p.id));
        }
        ("profile", None) => crate::applog::write("WARN", "rules", "the profile of this rule no longer exists"),
        _ => say(if fr { format!("Depuis plus de {} min. Cliquez pour voir ce qui l'utilise.", r.minutes) } else { format!("For more than {} min. Click to see what uses it.", r.minutes) }, page.into()),
    }
}

/// A rule drafted by the assistant: the user saves it, or not.
pub fn draft(st: &State, input: &Value) -> Result<Rule, String> {
    let one = |k: &str, ok: &[&str]| input[k].as_str().filter(|v| ok.contains(v)).map(String::from).ok_or(format!("{k}: one of {ok:?}"));
    let (metric, action) = (one("metric", &["ram", "cpu", "wsl_cache"])?, one("action", &["notify", "drop_caches", "profile"])?);
    let profile = input["profile_id"].as_str().unwrap_or("").to_string();
    if action == "profile" && !st.settings.read().unwrap().profiles.iter().any(|p| p.id == profile) {
        return Err("profile_id: unknown profile, see overview".into());
    }
    let above = input["above"].as_f64().ok_or("above: a number")?.clamp(1.0, if metric == "wsl_cache" { 512.0 } else { 99.0 });
    Ok(Rule { above, minutes: input["minutes"].as_i64().unwrap_or(5).clamp(1, 240), metric, action, profile, ..Default::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_waits_runs_once_and_starts_over() {
        let r = [Rule { id: "a".into(), ..Default::default() }, Rule { id: "off".into(), enabled: false, ..Default::default() }];
        let mut w = Watch::default();
        let mut at = |v: f64, t: i64| w.due(&r, |_| Some(v), t).len();
        assert_eq!((at(90.0, 0), at(90.0, 240)), (0, 0));
        assert_eq!(at(90.0, 300), 1);
        assert_eq!(at(90.0, 500), 0); // still above: said once
        assert_eq!(at(70.0, 600), 0);
        assert_eq!((at(90.0, 700), at(90.0, 950), at(90.0, 1050)), (0, 0, 0)); // above again, but too soon
        let mut t = 1050;
        while t < 2100 {
            assert_eq!(at(90.0, t), 0, "{t}");
            t += 200;
        }
        assert_eq!(at(90.0, 2110), 1);
        assert_eq!((at(70.0, 2200), at(90.0, 9000), at(90.0, 99000)), (0, 0, 0)); // PC asleep: starts over
        assert!(w.due(&r, |_| None, 99900).is_empty());
    }
}
