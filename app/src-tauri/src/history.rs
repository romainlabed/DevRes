//! SQLite history: memory samples, per-entity activity (for "idle since N days"), cached scans.

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::path::Path;

pub fn open(dir: &Path) -> rusqlite::Result<Connection> {
    std::fs::create_dir_all(dir).ok();
    let c = Connection::open(dir.join("devres.db"))?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS samples(
            ts INTEGER NOT NULL, win_used INTEGER, win_total INTEGER, standby INTEGER, compressed INTEGER,
            wsl_real INTEGER, wsl_cache INTEGER, docker_mem INTEGER);
         CREATE INDEX IF NOT EXISTS samples_ts ON samples(ts);
         CREATE TABLE IF NOT EXISTS activity(
            kind TEXT NOT NULL, key TEXT NOT NULL, label TEXT, first_seen INTEGER, last_seen INTEGER,
            last_active INTEGER, counter REAL, PRIMARY KEY(kind, key));
         CREATE TABLE IF NOT EXISTS proc_samples(ts INTEGER PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS gpu_samples(ts INTEGER PRIMARY KEY, data TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS scans(target TEXT PRIMARY KEY, ts INTEGER, data TEXT);
         CREATE TABLE IF NOT EXISTS cleanups(ts INTEGER NOT NULL, kind TEXT, label TEXT, gain INTEGER);
         CREATE TABLE IF NOT EXISTS ai_usage(ts INTEGER NOT NULL, provider TEXT, model TEXT, input INTEGER, output INTEGER);
         CREATE TABLE IF NOT EXISTS exe_seen(path TEXT PRIMARY KEY, first_seen INTEGER, last_seen INTEGER);",
    )?;
    // added with the AI agent: who ran the cleanup (app, ai, mcp); fails harmlessly once the column exists
    let _ = c.execute("ALTER TABLE cleanups ADD COLUMN source TEXT", []);
    // added with the CPU page
    let _ = c.execute("ALTER TABLE samples ADD COLUMN cpu REAL", []);
    Ok(c)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

pub struct Sample {
    pub win_used: u64,
    pub win_total: u64,
    pub standby: u64,
    pub compressed: u64,
    pub wsl_real: u64,
    pub wsl_cache: u64,
    pub docker_mem: u64,
    /// % of the machine, None when Windows is not measured
    pub cpu: Option<f64>,
}

pub fn add_sample(c: &Connection, s: &Sample) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO samples VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![now(), s.win_used as i64, s.win_total as i64, s.standby as i64, s.compressed as i64, s.wsl_real as i64, s.wsl_cache as i64, s.docker_mem as i64, s.cpu],
    )?;
    Ok(())
}

/// Memory samples are kept this long (one every 5 s): the charts go up to 7 days.
pub const SAMPLE_DAYS: i64 = 7;

/// Averaged samples over the `secs` before `to` (default now), at most ~300 points.
pub fn samples(c: &Connection, secs: i64, to: Option<i64>) -> rusqlite::Result<Vec<Value>> {
    let to = to.unwrap_or_else(now);
    let bucket = (secs / 300).max(1);
    let mut st = c.prepare(
        "SELECT (ts/?3)*?3 b, AVG(win_used), AVG(win_total), AVG(standby), AVG(compressed), AVG(wsl_real), AVG(wsl_cache), AVG(docker_mem), AVG(cpu)
         FROM samples WHERE ts >= ?1 AND ts <= ?2 GROUP BY b ORDER BY b",
    )?;
    let rows = st.query_map(params![to - secs, to, bucket], |r| {
        Ok(json!({
            "ts": r.get::<_, i64>(0)?, "win_used": r.get::<_, f64>(1)?, "win_total": r.get::<_, f64>(2)?,
            "standby": r.get::<_, f64>(3)?, "compressed": r.get::<_, f64>(4)?,
            "wsl_real": r.get::<_, f64>(5)?, "wsl_cache": r.get::<_, f64>(6)?, "docker_mem": r.get::<_, f64>(7)?,
            "cpu": r.get::<_, Option<f64>>(8)?,
        }))
    })?;
    rows.collect()
}

/// CPU part of the recorded process lists: `{ts, total, cores, procs: {"source:name": %}}`. One list per point, the
/// last of its slot: averaging a week would mean reading 60 000 lists.
pub fn cpu_history(c: &Connection, secs: i64, to: Option<i64>) -> rusqlite::Result<Vec<Value>> {
    let mut out = Vec::new();
    for (ts, v) in thinned(c, "proc_samples", secs, to)? {
        let list = v.as_array().map(Vec::as_slice).unwrap_or_default();
        let Some(all) = list.iter().find(|p| p[0] == "t") else { continue };
        let procs: serde_json::Map<String, Value> = list.iter()
            .filter(|p| p[1] != "…" && p[3].as_f64().is_some_and(|x| x > 0.0))
            .filter(|p| p[0] != "t")
            .map(|p| (format!("{}:{}", p[0].as_str().unwrap_or(""), p[1].as_str().unwrap_or("")), p[3].clone()))
            .collect();
        out.push(json!({ "ts": ts, "total": all[3], "temp": all[2].as_u64().filter(|t| *t > 0), "cores": all[4], "procs": procs }));
    }
    Ok(out)
}

/// Memory samples, each with the programs recorded in its slot: `procs: {"source:name": bytes}`. The older samples,
/// from before the lists were recorded, have none.
pub fn mem_history(c: &Connection, secs: i64, to: Option<i64>) -> rusqlite::Result<Vec<Value>> {
    let slot = |ts: i64| ts / (secs / 300).max(1);
    let samples = samples(c, secs, to)?;
    let lists = thinned(c, "proc_samples", secs, to)?;
    let first = lists.first().map_or(i64::MAX, |l| slot(l.0));
    let at = |s: &Value| slot(s["ts"].as_i64().unwrap_or(0));
    let mut out: Vec<Value> = samples.iter().filter(|s| at(s) < first).cloned().map(|mut s| {
        s["procs"] = json!({});
        s
    }).collect();
    for (ts, v) in lists {
        // lists are written with the sample of the same tick, or a few seconds after one
        let i = samples.partition_point(|s| at(s) <= slot(ts));
        let Some(mut s) = i.checked_sub(1).map(|i| samples[i].clone()).filter(|s| slot(ts) - at(s) <= 10) else { continue };
        let procs: serde_json::Map<String, Value> = v.as_array().into_iter().flatten()
            .filter(|p| p[0] != "t")
            .map(|p| (format!("{}:{}", p[0].as_str().unwrap_or(""), p[1].as_str().unwrap_or("")), p[2].clone()))
            .collect();
        s["ts"] = json!(ts);
        s["procs"] = Value::Object(procs);
        out.push(s);
    }
    Ok(out)
}

/// "2026-12-22 15:04", in the time zone of the PC.
pub fn local(c: &Connection, ts: i64) -> String {
    c.query_row("SELECT strftime('%Y-%m-%d %H:%M', ?1, 'unixepoch', 'localtime')", [ts], |r| r.get(0)).unwrap_or_default()
}

/// A period in a few numbers, for the assistant: average, peak, and the programs behind them. Names only, no command line.
pub fn summary(c: &Connection, secs: i64, to: i64) -> rusqlite::Result<Value> {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let name = |k: &str| match (k.split(':').next().unwrap_or(""), k.rsplit(':').next().unwrap_or("")) {
        ("s", _) => "Windows kernel".to_string(),
        ("k", _) => "WSL disk cache (reclaimable)".into(),
        ("l", n) => format!("{n} (WSL)"),
        ("c", n) => format!("{n} (container)"),
        (_, n) => n.into(),
    };
    // one series: `of` the point → value; `unit` scales the values shown
    let series = |points: &[Value], of: &dyn Fn(&Value) -> Option<f64>, unit: f64| -> Value {
        let v: Vec<(&Value, f64)> = points.iter().filter_map(|p| Some((p, of(p)?))).collect();
        let Some(top) = v.iter().max_by(|a, b| a.1.total_cmp(&b.1)) else { return Value::Null };
        let biggest = |m: Vec<(String, f64)>, n: usize| {
            let mut m = m;
            m.sort_by(|a, b| b.1.total_cmp(&a.1));
            m.into_iter().take(n).map(|(k, x)| json!([name(&k), round(x / unit)])).collect::<Vec<_>>()
        };
        let procs = |p: &Value| p["procs"].as_object().into_iter().flatten().filter(|(k, _)| !k.ends_with(":…")).filter_map(|(k, x)| Some((k.clone(), x.as_f64()?))).collect::<Vec<_>>();
        let mut sum: std::collections::HashMap<String, f64> = Default::default();
        let with = v.iter().filter(|p| p.0["procs"].as_object().is_some_and(|m| !m.is_empty())).count().max(1) as f64;
        v.iter().flat_map(|p| procs(p.0)).for_each(|(k, x)| *sum.entry(k).or_default() += x / with);
        json!({
            "average": round(v.iter().map(|p| p.1).sum::<f64>() / v.len() as f64 / unit), "peak": round(top.1 / unit), "peak_at": local(c, top.0["ts"].as_i64().unwrap_or(0)),
            "programs_at_peak": biggest(procs(top.0), 5), "programs_on_average": biggest(sum.into_iter().collect(), 8),
        })
    };
    let cpu = cpu_history(c, secs, Some(to))?;
    let mem = mem_history(c, secs, Some(to))?;
    // the busiest card at each moment
    let gpu: Vec<Value> = gpu_history(c, secs, Some(to))?.into_iter().map(|p| {
        let g = p["gpus"].as_array().into_iter().flatten().max_by(|a, b| a["util"].as_f64().unwrap_or(0.0).total_cmp(&b["util"].as_f64().unwrap_or(0.0))).cloned().unwrap_or_default();
        let procs: serde_json::Map<String, Value> = g["procs"].as_array().into_iter().flatten().filter_map(|x| Some((format!("w:{}", x[0].as_str()?), x[1].clone()))).collect();
        json!({ "ts": p["ts"], "util": g["util"], "procs": procs })
    }).collect();
    let gb = 1_073_741_824.0;
    Ok(json!({
        "from": local(c, to - secs), "to": local(c, to),
        "note": "null = nothing was recorded then (PC off, or Atlas not running)",
        "cpu_pct": series(&cpu, &|p| p["total"].as_f64(), 1.0), "cpu_temp_max_c": cpu.iter().filter_map(|p| p["temp"].as_u64()).max(),
        "ram_gb": series(&mem, &|p| p["win_used"].as_f64(), gb), "ram_total_gb": mem.last().and_then(|p| p["win_total"].as_f64()).map(|b| round(b / gb)),
        "gpu_pct": series(&gpu, &|p| p["util"].as_f64(), 1.0),
    }))
}

/// At most ~300 records of a (ts, data) table over the `secs` before `to`.
fn thinned(c: &Connection, table: &str, secs: i64, to: Option<i64>) -> rusqlite::Result<Vec<(i64, Value)>> {
    let to = to.unwrap_or_else(now);
    let mut st = c.prepare(&format!("SELECT ts, data FROM {table} WHERE ts IN (SELECT MAX(ts) FROM {table} WHERE ts BETWEEN ?1 AND ?2 GROUP BY ts/?3) ORDER BY ts"))?;
    let rows = st.query_map(params![to - secs, to, (secs / 300).max(1)], |r| Ok((r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default())))?;
    rows.collect()
}

/// `data`: the cards, as in the live snapshot (gpu::compact).
pub fn add_gpu_sample(c: &Connection, data: &Value) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO gpu_samples VALUES(?1, ?2)", params![now(), data.to_string()]).map(|_| ())
}

pub fn gpu_history(c: &Connection, secs: i64, to: Option<i64>) -> rusqlite::Result<Vec<Value>> {
    Ok(thinned(c, "gpu_samples", secs, to)?.into_iter().map(|(ts, v)| json!({ "ts": ts, "gpus": v })).collect())
}

/// Processes at one moment: `[[source, name, bytes, cpu %|null, details?], …]`, source being
/// "w" (Windows, details = MB of its big processes), "l:<distro>" (same), "c:<engine label>",
/// "s" (Windows kernel), "k" (WSL disk cache) or "t" (the whole machine, bytes = °C, details = % of each core). Name "…" = the small ones together.
pub fn add_proc_sample(c: &Connection, data: &Value) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO proc_samples VALUES(?1, ?2)", params![now(), data.to_string()]).map(|_| ())
}

/// The process list recorded closest to `ts`, None when there is none within `tol` seconds.
pub fn procs_at(c: &Connection, ts: i64, tol: i64) -> rusqlite::Result<Option<Value>> {
    let row: Option<(i64, String)> = c
        .query_row(
            "SELECT ts, data FROM proc_samples WHERE ts BETWEEN ?1 - ?2 AND ?1 + ?2 ORDER BY ABS(ts - ?1) LIMIT 1",
            params![ts, tol],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(row.and_then(|(ts, d)| Some(json!({ "ts": ts, "procs": serde_json::from_str::<Value>(&d).ok()? }))))
}

/// Records that an entity exists. `counter` is a monotonically growing usage counter
/// (CPU time); when it grows by more than `threshold` the entity counts as active now.
/// `active` forces activity (e.g. a container that was just started).
pub fn touch(c: &Connection, kind: &str, key: &str, label: &str, counter: f64, threshold: f64, active: bool) -> rusqlite::Result<()> {
    let t = now();
    let prev: Option<f64> = c
        .query_row("SELECT counter FROM activity WHERE kind=?1 AND key=?2", params![kind, key], |r| r.get(0))
        .optional()?;
    match prev {
        None => {
            c.execute(
                "INSERT INTO activity VALUES(?1,?2,?3,?4,?4,?4,?5)",
                params![kind, key, label, t, counter],
            )?;
        }
        Some(p) => {
            // counter went down = process restarted: count as activity
            let is_active = active || counter > p + threshold || counter < p;
            c.execute(
                "UPDATE activity SET label=?3, last_seen=?4, counter=?5, last_active=CASE WHEN ?6 THEN ?4 ELSE last_active END WHERE kind=?1 AND key=?2",
                params![kind, key, label, t, counter, is_active],
            )?;
        }
    }
    Ok(())
}

/// Seconds since last activity (None if never seen).
pub fn idle_secs(c: &Connection, kind: &str, key: &str) -> Option<i64> {
    c.query_row("SELECT last_active FROM activity WHERE kind=?1 AND key=?2", params![kind, key], |r| r.get::<_, i64>(0))
        .optional()
        .ok()
        .flatten()
        .map(|t| now() - t)
}

/// How long we have been observing (to tell "idle 3 days" from "we started 1 hour ago").
pub fn observed_secs(c: &Connection) -> i64 {
    c.query_row("SELECT MIN(ts) FROM samples", [], |r| r.get::<_, Option<i64>>(0)).ok().flatten().map(|t| now() - t).unwrap_or(0)
}

/// Logs a cleanup (gain is measured when the action reports it, else the estimate shown at the time).
/// source: app (Cleanup page), ai (assistant panel), mcp (coding agent) or auto (rules.rs).
pub fn add_cleanup(c: &Connection, kind: &str, label: &str, gain: u64, source: &str) -> rusqlite::Result<()> {
    c.execute("INSERT INTO cleanups(ts, kind, label, gain, source) VALUES(?1, ?2, ?3, ?4, ?5)", params![now(), kind, label, gain as i64, source]).map(|_| ())
}

/// Cleanups of the last `secs` seconds, newest first.
pub fn cleanups(c: &Connection, secs: i64) -> rusqlite::Result<Vec<Value>> {
    let mut st = c.prepare("SELECT ts, kind, label, gain, COALESCE(source, 'app') FROM cleanups WHERE ts >= ?1 ORDER BY ts DESC")?;
    let rows = st.query_map(params![now() - secs], |r| {
        Ok(json!({ "ts": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "label": r.get::<_, String>(2)?, "gain": r.get::<_, i64>(3)?, "source": r.get::<_, String>(4)? }))
    })?;
    rows.collect()
}

pub fn save_scan(c: &Connection, target: &str, data: &Value) -> rusqlite::Result<()> {
    c.execute("INSERT OR REPLACE INTO scans VALUES(?1,?2,?3)", params![target, now(), data.to_string()])?;
    Ok(())
}

pub fn get_scan(c: &Connection, target: &str) -> Option<(i64, Value)> {
    c.query_row("SELECT ts, data FROM scans WHERE target=?1", params![target], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .optional()
        .ok()
        .flatten()
        .and_then(|(ts, d)| serde_json::from_str(&d).ok().map(|v| (ts, v)))
}

pub fn scans_ts(c: &Connection) -> Vec<(String, i64)> {
    let Ok(mut st) = c.prepare("SELECT target, ts FROM scans") else { return vec![] };
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()).unwrap_or_default()
}

/// Tokens of one AI API call (kept past the history retention: it is the spending record).
pub fn add_ai_usage(c: &Connection, provider: &str, model: &str, input: u64, output: u64) -> rusqlite::Result<()> {
    c.execute("INSERT INTO ai_usage(ts, provider, model, input, output) VALUES(?1, ?2, ?3, ?4, ?5)", params![now(), provider, model, input as i64, output as i64]).map(|_| ())
}

/// AI usage of the last `secs` seconds, per provider and model.
pub fn ai_usage(c: &Connection, secs: i64) -> rusqlite::Result<Vec<Value>> {
    let mut st = c.prepare("SELECT provider, model, COUNT(*), SUM(input), SUM(output) FROM ai_usage WHERE ts >= ?1 GROUP BY provider, model ORDER BY SUM(input) + SUM(output) DESC")?;
    let rows = st.query_map(params![now() - secs], |r| {
        Ok(json!({ "provider": r.get::<_, String>(0)?, "model": r.get::<_, String>(1)?, "calls": r.get::<_, i64>(2)?, "input": r.get::<_, i64>(3)?, "output": r.get::<_, i64>(4)? }))
    })?;
    rows.collect()
}

/// Windows executables seen running (lowercase paths): the "last use" of installed programs.
/// Kept past the history retention, up to 400 days: a program unused for months is the point.
pub fn touch_exes(c: &Connection, paths: &[String]) -> rusqlite::Result<()> {
    let t = now();
    let tx = c.unchecked_transaction()?;
    for p in paths {
        tx.execute(
            "INSERT INTO exe_seen VALUES(?1, ?2, ?2) ON CONFLICT(path) DO UPDATE SET last_seen = ?2",
            params![p, t],
        )?;
    }
    tx.commit()
}

/// (path, last_seen) of every executable seen, and since when DevRes watches them.
pub fn exes(c: &Connection) -> (Vec<(String, i64)>, Option<i64>) {
    let list = c
        .prepare("SELECT path, last_seen FROM exe_seen")
        .and_then(|mut st| st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|r| r.flatten().collect()))
        .unwrap_or_default();
    let since = c.query_row("SELECT MIN(first_seen) FROM exe_seen", [], |r| r.get::<_, Option<i64>>(0)).ok().flatten();
    (list, since)
}

pub fn prune(c: &Connection, retention_days: u32) -> rusqlite::Result<()> {
    let cutoff = now() - retention_days as i64 * 86400;
    let samples = cutoff.max(now() - SAMPLE_DAYS * 86400);
    c.execute("DELETE FROM samples WHERE ts < ?1", params![samples])?;
    c.execute("DELETE FROM proc_samples WHERE ts < ?1", params![samples])?;
    c.execute("DELETE FROM gpu_samples WHERE ts < ?1", params![samples])?;
    c.execute("DELETE FROM activity WHERE last_seen < ?1", params![cutoff])?;
    c.execute("DELETE FROM exe_seen WHERE last_seen < ?1", params![now() - 400 * 86400])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_names_the_peak_and_its_programs() {
        let dir = std::env::temp_dir().join(format!("devres-sum-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = open(&dir).unwrap();
        let t = now() - 1000;
        for (i, (total, game)) in [(20.0, 5.0), (90.0, 70.0), (10.0, 0.0)].into_iter().enumerate() {
            let ts = t + i as i64 * 60;
            c.execute("INSERT INTO samples VALUES(?1,?2,?3,0,0,0,0,0,?4)", params![ts, 8i64 << 30, 16i64 << 30, total]).unwrap();
            let data = json!([["w", "game", 2u64 << 30, game], ["l:Ubuntu", "Node.js", 1u64 << 30, 3.0], ["w", "…", 5, 1.0], ["t", "", 71, total, [1, 2]]]);
            c.execute("INSERT INTO proc_samples VALUES(?1, ?2)", params![ts, data.to_string()]).unwrap();
        }
        let v = summary(&c, 900, t + 300).unwrap();
        assert_eq!((&v["cpu_pct"]["average"], &v["cpu_pct"]["peak"], &v["cpu_temp_max_c"]), (&json!(40.0), &json!(90.0), &json!(71)));
        assert_eq!(v["cpu_pct"]["peak_at"], json!(local(&c, t + 60)));
        assert_eq!(v["cpu_pct"]["programs_at_peak"], json!([["game", 70.0], ["Node.js (WSL)", 3.0]]));
        assert_eq!(v["cpu_pct"]["programs_on_average"], json!([["game", 25.0], ["Node.js (WSL)", 3.0]])); // (5 + 70 + 0) / 3
        assert_eq!((&v["ram_gb"]["peak"], &v["ram_total_gb"], &v["ram_gb"]["programs_at_peak"][0]), (&json!(8.0), &json!(16.0), &json!(["game", 2.0])));
        assert!(v["gpu_pct"].is_null() && summary(&c, 60, t - 5000).unwrap()["cpu_pct"].is_null()); // nothing recorded
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn activity_tracks_counter_growth() {
        let dir = std::env::temp_dir().join(format!("devres-db-{}", std::process::id()));
        let c = open(&dir).unwrap();
        touch(&c, "svc", "a", "a", 10.0, 1.0, false).unwrap();
        c.execute("UPDATE activity SET last_active = last_active - 1000", []).unwrap();
        touch(&c, "svc", "a", "a", 10.5, 1.0, false).unwrap();
        assert!(idle_secs(&c, "svc", "a").unwrap() >= 1000);
        touch(&c, "svc", "a", "a", 20.0, 1.0, false).unwrap();
        assert!(idle_secs(&c, "svc", "a").unwrap() < 5);
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn samples_window_and_prune() {
        let dir = std::env::temp_dir().join(format!("devres-smp-{}", std::process::id()));
        let c = open(&dir).unwrap();
        let s = Sample { win_used: 1, win_total: 2, standby: 0, compressed: 0, wsl_real: 0, wsl_cache: 0, docker_mem: 0, cpu: Some(50.0) };
        for age in [8 * 86400, 5400, 600] {
            add_sample(&c, &s).unwrap();
            c.execute("UPDATE samples SET ts = ts - ?1 WHERE ts > ?2", params![age, now() - 60]).unwrap();
        }
        assert_eq!(samples(&c, 3600, None).unwrap()[0]["cpu"], 50.0);
        assert_eq!(samples(&c, 3600, None).unwrap().len(), 1);
        assert_eq!(samples(&c, 3600, Some(now() - 3600)).unwrap().len(), 1); // the 1.5 h old one
        prune(&c, 90).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn procs_at_takes_the_closest_and_reports_gaps() {
        let dir = std::env::temp_dir().join(format!("devres-procs-{}", std::process::id()));
        let c = open(&dir).unwrap();
        let t = now();
        for (ts, name) in [(t - 8 * 86400, "old"), (t - 100, "a"), (t - 60, "b")] {
            c.execute("INSERT INTO proc_samples VALUES(?1, ?2)", params![ts, json!([["w", name, 1, null]]).to_string()]).unwrap();
        }
        assert_eq!(procs_at(&c, t - 85, 30).unwrap().unwrap()["procs"][0][1], "a");
        assert_eq!(procs_at(&c, t - 70, 30).unwrap().unwrap()["procs"][0][1], "b");
        assert!(procs_at(&c, t - 5000, 30).unwrap().is_none());
        prune(&c, 90).unwrap();
        assert!(procs_at(&c, t - 8 * 86400, 30).unwrap().is_none());
        assert!(procs_at(&c, t - 100, 0).unwrap().is_some());
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn mem_history_joins_samples_and_lists() {
        let dir = std::env::temp_dir().join(format!("devres-memh-{}", std::process::id()));
        let c = open(&dir).unwrap();
        for ts in [1000, 1005, 1010, 1015] {
            c.execute("INSERT INTO samples VALUES(?1,?2,100,0,0,0,0,0,NULL)", params![ts, ts - 990]).unwrap();
        }
        for ts in [1006, 1015, 2000] {
            let d = json!([["w", "a", 7, 1.5], ["w", "…", 2, 0.0], ["s", "kernel", 3, null], ["t", "", 0, 40.0, [10]]]);
            c.execute("INSERT INTO proc_samples VALUES(?1, ?2)", params![ts, d.to_string()]).unwrap();
        }
        let v = mem_history(&c, 1200, Some(2000)).unwrap(); // slots of 4 s; 2000: no sample around
        let got: Vec<_> = v.iter().map(|x| (x["ts"].as_i64().unwrap(), x["win_used"].as_f64().unwrap(), x["procs"].as_object().unwrap().len())).collect();
        assert_eq!(got, [(1000, 10.0, 0), (1006, 15.0, 3), (1015, 25.0, 3)]);
        assert_eq!(v[1]["procs"], json!({ "w:a": 7, "w:…": 2, "s:kernel": 3 }));
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn cpu_history_thins_out_and_skips_lists_without_total() {
        let dir = std::env::temp_dir().join(format!("devres-cpuh-{}", std::process::id()));
        let c = open(&dir).unwrap();
        for ts in 1000..1020 {
            let d = json!([["w", "a", 9, 1.5], ["w", "b", 9, 0.0], ["w", "…", 9, 2.0], ["t", "", 0, 40.0, [10, 70]]]);
            c.execute("INSERT INTO proc_samples VALUES(?1, ?2)", params![ts, d.to_string()]).unwrap();
        }
        c.execute("INSERT INTO proc_samples VALUES(900, '[[\"w\",\"old\",1,null]]')", []).unwrap();
        let v = cpu_history(&c, 3000, Some(1019)).unwrap(); // slots of 10 s
        assert_eq!(v.iter().map(|x| x["ts"].as_i64().unwrap()).collect::<Vec<_>>(), [1009, 1019]);
        assert_eq!(v[0], json!({ "ts": 1009, "total": 40.0, "temp": null, "cores": [10, 70], "procs": { "w:a": 1.5 } }));
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn cleanups_are_logged_newest_first() {
        let dir = std::env::temp_dir().join(format!("devres-cl-{}", std::process::id()));
        let c = open(&dir).unwrap();
        add_cleanup(&c, "image", "old", 5, "app").unwrap();
        c.execute("UPDATE cleanups SET ts = ts - 10", []).unwrap();
        add_cleanup(&c, "dev_cache", "new", 7, "mcp").unwrap();
        let v = cleanups(&c, 3600).unwrap();
        assert_eq!(v.len(), 2);
        assert_eq!(v[0]["label"], "new");
        assert_eq!(v[1]["gain"], 5);
        assert_eq!(v[0]["source"], "mcp");
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn exes_keep_first_and_last_seen() {
        let dir = std::env::temp_dir().join(format!("devres-exe-{}", std::process::id()));
        let c = open(&dir).unwrap();
        touch_exes(&c, &["c:\\a\\a.exe".into()]).unwrap();
        c.execute("UPDATE exe_seen SET first_seen = 5, last_seen = 5", []).unwrap();
        touch_exes(&c, &["c:\\a\\a.exe".into(), "c:\\b.exe".into()]).unwrap();
        let (list, since) = exes(&c);
        assert_eq!(since, Some(5));
        assert_eq!(list.len(), 2);
        assert!(list.iter().all(|(_, t)| *t > 5));
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn ai_usage_sums_per_model_within_period() {
        let dir = std::env::temp_dir().join(format!("devres-ai-{}", std::process::id()));
        let c = open(&dir).unwrap();
        add_ai_usage(&c, "claude", "h", 100, 10).unwrap();
        add_ai_usage(&c, "claude", "h", 50, 5).unwrap();
        add_ai_usage(&c, "openai", "g", 1, 1).unwrap();
        c.execute("UPDATE ai_usage SET ts = ts - 100000 WHERE model = 'g'", []).unwrap();
        let v = ai_usage(&c, 3600).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!((v[0]["calls"].as_i64(), v[0]["input"].as_i64(), v[0]["output"].as_i64()), (Some(2), Some(150), Some(15)));
        assert_eq!(ai_usage(&c, 1_000_000).unwrap().len(), 2);
        drop(c);
        std::fs::remove_dir_all(dir).ok();
    }
}
