//! "What can I cut?" — RAM and disk candidates ranked by estimated gain.

use crate::collector::State;
use crate::{docker, history};
use serde_json::{json, Value};

const DAY: i64 = 86400;
const ESSENTIAL: &[&str] = &["systemd-", "dbus", "user@", "user-", "init.scope", "wsl-pro", "ssh", "cron", "rsyslog", "session-"];

/// "2026-12-01T10:00:00.123456789Z" → unix seconds.
pub fn parse_rfc3339(s: &str) -> Option<i64> {
    let (y, mo, d) = (s.get(0..4)?.parse::<i64>().ok()?, s.get(5..7)?.parse::<i64>().ok()?, s.get(8..10)?.parse::<i64>().ok()?);
    let (h, mi, se) = (s.get(11..13)?.parse::<i64>().ok()?, s.get(14..16)?.parse::<i64>().ok()?, s.get(17..19)?.parse::<i64>().ok()?);
    if y < 1971 {
        return None; // Docker uses 0001-01-01 for "never"
    }
    // days from civil (Howard Hinnant)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if mo > 2 { mo - 3 } else { mo + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * DAY + h * 3600 + mi * 60 + se)
}

pub fn item(kind: &str, resource: &str, label: String, detail: String, gain: u64, idle: Option<i64>, action: Value) -> Value {
    json!({ "id": format!("{kind}:{label}:{detail}"), "kind": kind, "resource": resource, "label": label, "detail": detail, "gain": gain, "idle_secs": idle, "action": action })
}

pub fn compute(st: &State) -> Value {
    let snap = st.last.read().unwrap().clone();
    let now = history::now();
    let mut out: Vec<Value> = Vec::new();
    let db = st.db.lock().unwrap();
    let observed = history::observed_secs(&db);

    // WSL page cache
    if let Some(cache) = snap["wsl"]["vm"]["cache"].as_u64() {
        if cache > 1 << 30 {
            out.push(item("wsl_cache", "ram", "Cache disque WSL".into(), "drop_caches".into(), cache, None, json!({ "type": "drop_caches" })));
        }
    }

    // systemd services idle for > 1 day
    for d in snap["wsl"]["per_distro"].as_array().into_iter().flatten() {
        let dn = d["name"].as_str().unwrap_or("");
        for s in d["services"].as_array().into_iter().flatten() {
            let n = s["name"].as_str().unwrap_or("");
            let mem = s["mem"].as_u64().unwrap_or(0);
            if mem < 30 << 20 || !n.ends_with(".service") || ESSENTIAL.iter().any(|e| n.starts_with(e)) {
                continue;
            }
            if let Some(idle) = history::idle_secs(&db, "service", &format!("{dn}/{n}")) {
                if idle > DAY && observed > DAY {
                    out.push(item("service", "ram", n.into(), dn.into(), mem, Some(idle), json!({ "type": "systemctl", "distro": dn, "unit": n, "action": "stop" })));
                }
            }
        }
    }

    // Windows apps idle for > 1 day (system processes never offered)
    for g in snap["windows"]["groups"].as_array().into_iter().flatten() {
        let n = g["name"].as_str().unwrap_or("");
        let mem = g["mem"].as_u64().unwrap_or(0);
        if mem < 300 << 20 || crate::winsys::protected_name(n) {
            continue;
        }
        if let Some(idle) = history::idle_secs(&db, "winapp", &n.to_lowercase()) {
            if idle > DAY && observed > DAY {
                out.push(item("win_app", "ram", n.into(), "Windows".into(), mem, Some(idle), json!({ "type": "win_kill", "name": n })));
            }
        }
    }

    // Docker
    let engines = st.engines.read().unwrap().clone();
    let dfs = st.docker_df.read().unwrap().clone();
    for e in snap["docker"]["engines"].as_array().into_iter().flatten() {
        let eid = e["id"].as_str().unwrap_or("").to_string();
        let Some(engine) = engines.iter().find(|x| x.id == eid) else { continue };
        let df = dfs.get(&eid).map(|d| d.1.clone()).unwrap_or(Value::Null);
        let size_rw = |id: &str| df["containers"].as_array().and_then(|a| a.iter().find(|c| c["id"] == id)).and_then(|c| c["size_rw"].as_u64()).unwrap_or(0);
        for c in e["containers"].as_array().into_iter().flatten() {
            let id = c["id"].as_str().unwrap_or("");
            let name = c["name"].as_str().unwrap_or("").to_string();
            if c["state"] == "running" {
                if let Some(idle) = history::idle_secs(&db, "container", id) {
                    if idle > DAY && observed > DAY {
                        out.push(item("container", "ram", name, e["label"].as_str().unwrap_or("").into(), c["mem"].as_u64().unwrap_or(0), Some(idle),
                            json!({ "type": "docker", "engine": eid, "kind": "container", "id": id, "op": "stop" })));
                    }
                }
            } else {
                let fin = docker::finished_at(&engine.transport, &st.pool, id).and_then(|f| parse_rfc3339(&f));
                let idle = fin.or(c["created"].as_i64()).map(|t| now - t);
                out.push(item("container_stopped", "disk", name, c["image"].as_str().unwrap_or("").into(), size_rw(id), idle,
                    json!({ "type": "docker", "engine": eid, "kind": "container", "id": id, "op": "remove" })));
            }
        }
        for i in df["images"].as_array().into_iter().flatten() {
            if i["containers"].as_i64().unwrap_or(0) > 0 {
                continue;
            }
            let tag = i["tags"][0].as_str().filter(|t| *t != "<none>:<none>").unwrap_or("<sans tag>").to_string();
            let gain = i["size"].as_u64().unwrap_or(0).saturating_sub(i["shared"].as_u64().unwrap_or(0).min(i["size"].as_u64().unwrap_or(0)));
            out.push(item("image", "disk", tag, i["id"].as_str().unwrap_or("").chars().skip(7).take(12).collect(), gain,
                i["created"].as_i64().map(|t| now - t), json!({ "type": "docker", "engine": eid, "kind": "image", "id": i["id"], "op": "remove" })));
        }
        for v in df["volumes"].as_array().into_iter().flatten() {
            if v["refs"].as_i64().unwrap_or(0) > 0 {
                continue;
            }
            let name = v["name"].as_str().unwrap_or("").to_string();
            out.push(item("volume", "disk", name.clone(), v["project"].as_str().unwrap_or("").into(), v["size"].as_u64().unwrap_or(0),
                v["created"].as_str().and_then(parse_rfc3339).map(|t| now - t), json!({ "type": "docker", "engine": eid, "kind": "volume", "id": name, "op": "remove" })));
        }
        let unused: u64 = df["build_cache"].as_array().into_iter().flatten().filter(|b| b["in_use"] != true).map(|b| b["size"].as_u64().unwrap_or(0)).sum();
        if unused > 100 << 20 {
            let last = df["build_cache"].as_array().into_iter().flatten().filter_map(|b| b["last_used"].as_str().and_then(parse_rfc3339)).max();
            out.push(item("build_cache", "disk", "Cache de build".into(), e["label"].as_str().unwrap_or("").into(), unused, last.map(|t| now - t),
                json!({ "type": "docker", "engine": eid, "kind": "build_cache", "id": "all", "op": "prune" })));
        }
    }

    // VHDX bigger on Windows than what they hold
    for v in snap["storage"]["vhdx"].as_array().into_iter().flatten() {
        let r = v["reclaimable"].as_u64().unwrap_or(0);
        if r > 2 << 30 {
            let owner = v["owner"].as_str().unwrap_or("").to_string();
            let action = if v["sparse"] == false && owner != "docker-desktop-data" {
                json!({ "type": "sparse", "distro": owner })
            } else {
                json!({ "type": "compact", "path": v["path"] })
            };
            out.push(item("vhdx", "disk", owner, v["path"].as_str().unwrap_or("").into(), r, None, action));
        }
    }

    // dev caches found by the last cache scan, untouched for 30 days
    for (target, _) in history::scans_ts(&db) {
        let Some(distro) = target.strip_prefix("caches:") else { continue };
        let Some((_, list)) = history::get_scan(&db, &target) else { continue };
        for c in list.as_array().into_iter().flatten() {
            let idle = c["mtime"].as_i64().map(|t| now - t);
            if idle.unwrap_or(0) > 30 * DAY && c["size"].as_u64().unwrap_or(0) > 50 << 20 {
                let path = c["path"].as_str().unwrap_or("").to_string();
                out.push(item("dev_cache", "disk", path.clone(), format!("{} · {distro}", c["kind"].as_str().unwrap_or("")), c["size"].as_u64().unwrap_or(0), idle,
                    json!({ "type": "clean", "distro": distro, "path": path })));
            }
        }
    }

    // installed programs, big and unused (from the last computed list)
    let s = st.settings.read().unwrap().clone();
    if s.modules.programs && s.programs.candidates {
        let since = history::exes(&db).1;
        if let Some((_, list)) = history::get_scan(&db, "programs") {
            out.extend(program_candidates(&list, &s.programs, since, now));
        }
    }

    let ignored = st.settings.read().unwrap().ignored.clone();
    out.retain(|c| !ignored.iter().any(|i| c["id"].as_str() == Some(i)));
    out.sort_by_key(|c| std::cmp::Reverse(c["gain"].as_u64().unwrap_or(0)));
    json!({ "items": out, "observed_secs": observed })
}

/// Programs over the size threshold that nobody ran for `idle_days` (or that DevRes never saw running in that time).
/// Shared components, critical or depended-on programs are never offered.
pub fn program_candidates(list: &Value, cfg: &crate::settings::Programs, since: Option<i64>, now: i64) -> Vec<Value> {
    let min = (cfg.min_size_gb * 1_073_741_824.0) as u64;
    let window = cfg.idle_days as i64 * DAY;
    list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["hidden"] != true && p["runtime"].is_null() && !matches!(p["risk"].as_str(), Some("critical" | "danger")))
        .filter(|p| p["size"].as_u64().unwrap_or(0) >= min)
        .filter_map(|p| {
            let idle = match p["last_used"].as_i64() {
                Some(t) => now - t,
                None => now - since?, // never seen since DevRes started watching
            };
            (idle >= window).then(|| {
                let detail = [p["publisher"].as_str().unwrap_or(""), p["version"].as_str().unwrap_or("")].iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
                item("program", "disk", p["name"].as_str().unwrap_or("").into(), detail, p["size"].as_u64().unwrap_or(0), Some(idle), json!({ "type": "uninstall", "key": p["key"] }))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_dates() {
        assert_eq!(super::parse_rfc3339("1970-01-02T00:00:00Z"), None);
        assert_eq!(super::parse_rfc3339("2026-12-08T00:00:00.5Z"), Some(1796688000));
        assert_eq!(super::parse_rfc3339("0001-01-01T00:00:00Z"), None);
    }

    #[test]
    fn offers_big_unused_programs_only() {
        use serde_json::json;
        let cfg = crate::settings::Programs::default();
        let now = 1_000 * super::DAY;
        let gb = 1u64 << 30;
        let p = |name: &str, size: u64, last: Option<i64>, risk: &str, runtime: Option<&str>| json!({ "key": name, "name": name, "size": size, "last_used": last, "risk": risk, "runtime": runtime, "hidden": false });
        let list = json!({ "items": [
            p("old", 2 * gb, Some(now - 100 * super::DAY), "ok", None),
            p("recent", 2 * gb, Some(now - 5 * super::DAY), "ok", None),
            p("small", gb / 10, Some(now - 100 * super::DAY), "ok", None),
            p("needed", 2 * gb, Some(now - 100 * super::DAY), "danger", None),
            p("runtime", 2 * gb, None, "warn", Some("dotnet")),
            p("never", 2 * gb, None, "ok", None),
        ]});
        let names = |v: Vec<serde_json::Value>| v.iter().map(|c| c["label"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(super::program_candidates(&list, &cfg, Some(now - 10 * super::DAY), now)), vec!["old"]);
        assert_eq!(names(super::program_candidates(&list, &cfg, Some(now - 200 * super::DAY), now)), vec!["old", "never"]);
    }
}
