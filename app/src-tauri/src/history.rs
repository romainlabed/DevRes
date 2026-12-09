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
         CREATE TABLE IF NOT EXISTS scans(target TEXT PRIMARY KEY, ts INTEGER, data TEXT);
         CREATE TABLE IF NOT EXISTS cleanups(ts INTEGER NOT NULL, kind TEXT, label TEXT, gain INTEGER);
         CREATE TABLE IF NOT EXISTS ai_usage(ts INTEGER NOT NULL, provider TEXT, model TEXT, input INTEGER, output INTEGER);
         CREATE TABLE IF NOT EXISTS exe_seen(path TEXT PRIMARY KEY, first_seen INTEGER, last_seen INTEGER);",
    )?;
    // added with the AI agent: who ran the cleanup (app, ai, mcp); fails harmlessly once the column exists
    let _ = c.execute("ALTER TABLE cleanups ADD COLUMN source TEXT", []);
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
}

pub fn add_sample(c: &Connection, s: &Sample) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO samples VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![now(), s.win_used as i64, s.win_total as i64, s.standby as i64, s.compressed as i64, s.wsl_real as i64, s.wsl_cache as i64, s.docker_mem as i64],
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
        "SELECT (ts/?3)*?3 b, AVG(win_used), AVG(win_total), AVG(standby), AVG(compressed), AVG(wsl_real), AVG(wsl_cache), AVG(docker_mem)
         FROM samples WHERE ts >= ?1 AND ts <= ?2 GROUP BY b ORDER BY b",
    )?;
    let rows = st.query_map(params![to - secs, to, bucket], |r| {
        Ok(json!({
            "ts": r.get::<_, i64>(0)?, "win_used": r.get::<_, f64>(1)?, "win_total": r.get::<_, f64>(2)?,
            "standby": r.get::<_, f64>(3)?, "compressed": r.get::<_, f64>(4)?,
            "wsl_real": r.get::<_, f64>(5)?, "wsl_cache": r.get::<_, f64>(6)?, "docker_mem": r.get::<_, f64>(7)?,
        }))
    })?;
    rows.collect()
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
/// source: app (Cleanup page), ai (assistant panel) or mcp (coding agent).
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
    c.execute("DELETE FROM samples WHERE ts < ?1", params![cutoff.max(now() - SAMPLE_DAYS * 86400)])?;
    c.execute("DELETE FROM activity WHERE last_seen < ?1", params![cutoff])?;
    c.execute("DELETE FROM exe_seen WHERE last_seen < ?1", params![now() - 400 * 86400])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let s = Sample { win_used: 1, win_total: 2, standby: 0, compressed: 0, wsl_real: 0, wsl_cache: 0, docker_mem: 0 };
        for age in [8 * 86400, 5400, 600] {
            add_sample(&c, &s).unwrap();
            c.execute("UPDATE samples SET ts = ts - ?1 WHERE ts > ?2", params![age, now() - 60]).unwrap();
        }
        assert_eq!(samples(&c, 3600, None).unwrap().len(), 1);
        assert_eq!(samples(&c, 3600, Some(now() - 3600)).unwrap().len(), 1); // the 1.5 h old one
        prune(&c, 90).unwrap();
        let n: i64 = c.query_row("SELECT COUNT(*) FROM samples", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 2);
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
