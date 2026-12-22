//! Tauri commands called by the UI. Every destructive one is confirmed in the UI first.
use std::collections::HashMap;

use crate::collector::State;
use crate::settings::Settings;
use crate::{agent, ai, candidates, history, profiles, programs, scan, settings, tools, wsl};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

type R<T> = Result<T, String>;

async fn blocking<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&State) -> R<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<State>();
        let r = f(&st);
        st.wake();
        r
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_snapshot(st: tauri::State<State>) -> Value {
    st.last.read().unwrap().clone()
}

#[tauri::command]
pub fn set_visible(st: tauri::State<State>, visible: bool) {
    let was = st.visible.swap(visible, Ordering::Relaxed);
    if visible && !was {
        st.wake();
    }
}

#[tauri::command]
pub fn get_settings(st: tauri::State<State>) -> Settings {
    st.settings.read().unwrap().clone()
}

#[tauri::command]
pub fn save_settings(app: AppHandle, st: tauri::State<State>, new: Settings) -> R<()> {
    settings::save(&st.dir, &new)?;
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if new.autostart != al.is_enabled().unwrap_or(false) {
        let _ = if new.autostart { al.enable() } else { al.disable() };
    }
    let menu = |s: &Settings| json!([s.profiles, s.language]);
    let changed = menu(&st.settings.read().unwrap()) != menu(&new);
    *st.settings.write().unwrap() = new;
    if changed {
        profiles::refresh(&app);
    }
    st.wake();
    Ok(())
}

#[tauri::command]
pub fn history(st: tauri::State<State>, secs: i64, to: Option<i64>) -> R<Vec<Value>> {
    history::samples(&st.db.lock().unwrap(), secs, to).map_err(|e| e.to_string())
}

/// CPU of the machine, of each core and of each program over the `secs` before `to`, at most ~300 points.
#[tauri::command]
pub fn cpu_history(st: tauri::State<State>, secs: i64, to: Option<i64>) -> R<Vec<Value>> {
    history::cpu_history(&st.db.lock().unwrap(), secs, to).map_err(|e| e.to_string())
}

/// Memory of the PC and of each program over the `secs` before `to`, at most ~300 points.
#[tauri::command]
pub fn mem_history(st: tauri::State<State>, secs: i64, to: Option<i64>) -> R<Vec<Value>> {
    history::mem_history(&st.db.lock().unwrap(), secs, to).map_err(|e| e.to_string())
}

/// The graphics cards over the `secs` before `to`, at most ~300 points.
#[tauri::command]
pub fn gpu_history(st: tauri::State<State>, secs: i64, to: Option<i64>) -> R<Vec<Value>> {
    history::gpu_history(&st.db.lock().unwrap(), secs, to).map_err(|e| e.to_string())
}

/// Processes recorded closest to `ts`. `span`: seconds one point of the chart covers.
#[tauri::command]
pub fn processes_at(st: tauri::State<State>, ts: i64, span: i64) -> R<Option<Value>> {
    let s = st.settings.read().unwrap();
    let tol = span.max(2 * s.proc_history_secs.max(s.interval_bg_ms / 1000) as i64);
    history::procs_at(&st.db.lock().unwrap(), ts, tol).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_candidates(app: AppHandle) -> R<Value> {
    blocking(app, |st| Ok(candidates::compute(st))).await
}

#[tauri::command]
pub fn log_cleanup(st: tauri::State<State>, kind: String, label: String, gain: u64) -> R<()> {
    history::add_cleanup(&st.db.lock().unwrap(), &kind, &label, gain, "app").map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cleanups(st: tauri::State<State>, secs: i64) -> R<Vec<Value>> {
    history::cleanups(&st.db.lock().unwrap(), secs).map_err(|e| e.to_string())
}

// ---------- WSL ----------

#[tauri::command]
pub async fn drop_caches(app: AppHandle, level: u8) -> R<()> {
    blocking(app, move |st| tools::drop_caches(st, level)).await
}

#[tauri::command]
pub async fn distro_terminate(app: AppHandle, name: String) -> R<String> {
    blocking(app, move |st| {
        st.pool.retain(&[]);
        wsl::terminate(&name)
    })
    .await
}

#[tauri::command]
pub async fn wsl_shutdown(app: AppHandle) -> R<String> {
    blocking(app, |st| {
        st.pool.retain(&[]);
        wsl::shutdown()
    })
    .await
}

#[tauri::command]
pub fn wslconfig_get() -> Value {
    let p = wsl::wslconfig_path();
    let text = std::fs::read_to_string(&p).unwrap_or_default();
    let g = |s: &str, k: &str| wsl::ini_get(&text, s, k);
    json!({
        "path": p, "text": text,
        "memory": g("wsl2", "memory"), "swap": g("wsl2", "swap"), "processors": g("wsl2", "processors"),
        "autoMemoryReclaim": g("experimental", "autoMemoryReclaim").or(g("wsl2", "autoMemoryReclaim")),
        "sparseVhd": g("experimental", "sparseVhd").or(g("wsl2", "sparseVhd")),
        "vmIdleTimeout": g("wsl2", "vmIdleTimeout"),
    })
}

#[tauri::command]
pub fn wslconfig_set(changes: Vec<(String, String, Option<String>)>) -> R<String> {
    wsl::wslconfig_apply(&changes)
}

#[tauri::command]
pub async fn set_sparse(app: AppHandle, distro: String, on: bool) -> R<String> {
    blocking(app, move |st| tools::set_sparse(st, &distro, on)).await
}

#[tauri::command]
pub async fn fstrim(app: AppHandle, distro: String) -> R<String> {
    blocking(app, move |st| tools::fstrim(st, &distro)).await
}

#[tauri::command]
pub async fn compact_vhdx(app: AppHandle, path: String) -> R<Value> {
    blocking(app, move |st| tools::compact(st, &path)).await
}

#[tauri::command]
pub async fn systemctl(app: AppHandle, distro: String, unit: String, action: String) -> R<String> {
    blocking(app, move |st| tools::systemctl(st, &distro, &unit, &action)).await
}

/// Windows app (all its processes) or one of its processes; system processes are refused in winsys::kill.
#[tauri::command]
pub async fn kill_windows(app: AppHandle, name: String, pid: Option<u32>) -> R<u32> {
    blocking(app, move |st| tools::kill_windows(st, &name, pid)).await
}

#[tauri::command]
pub async fn kill_process(app: AppHandle, distro: String, pid: i64, force: bool) -> R<()> {
    blocking(app, move |st| tools::kill_wsl(st, &distro, pid, force)).await
}

#[tauri::command]
pub async fn clean_path(app: AppHandle, distro: String, path: String) -> R<u64> {
    blocking(app, move |st| tools::clean_path(st, &distro, &path)).await
}

// ---------- Docker ----------

#[tauri::command]
pub async fn docker_action(app: AppHandle, engine: String, kind: String, id: String, op: String) -> R<String> {
    blocking(app, move |st| tools::docker_action(st, &engine, &kind, &id, &op)).await
}

#[tauri::command]
pub async fn docker_refresh_df(app: AppHandle) -> R<()> {
    blocking(app, |st| {
        crate::collector::refresh_docker_df(st);
        Ok(())
    })
    .await
}

// ---------- Windows files ----------

#[tauri::command]
pub async fn trash_path(app: AppHandle, path: String) -> R<()> {
    blocking(app, move |_| tools::trash_path(&path)).await
}

#[tauri::command]
pub fn open_path(path: String) -> R<()> {
    let p = if let Some(rest) = path.strip_prefix("wsl:") {
        // wsl:<distro>:<linux path>
        let (d, lp) = rest.split_once(':').ok_or("bad path")?;
        format!("\\\\wsl.localhost\\{d}{}", lp.replace('/', "\\"))
    } else {
        path
    };
    crate::util::cmd("explorer.exe").arg(format!("/select,{p}")).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn app_log(level: String, src: String, msg: String) {
    let level = if level == "ERROR" || level == "WARN" { level } else { "INFO".into() };
    crate::applog::write(&level, &src.chars().take(30).collect::<String>(), &msg.chars().take(4000).collect::<String>());
}

/// Last log entries and the file's path.
#[tauri::command]
pub fn get_logs(n: usize) -> Value {
    json!({ "path": crate::applog::path(), "text": crate::applog::tail(n.min(2000)) })
}

// ---------- scans ----------

/// target: a volume mount ("C:\\"), "wsl:<distro>" (whole distro disk) or "caches:<distro>" (dev caches).
pub fn start_scan(app: AppHandle, target: String) {
    let st = app.state::<State>();
    if !st.scanning.lock().unwrap().insert(target.clone()) {
        return;
    }
    let _ = app.emit("scan-progress", json!({ "target": target, "count": 0 }));
    std::thread::spawn(move || {
        let st = app.state::<State>();
        let progress = Arc::new(AtomicU64::new(0));
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        {
            let (app, target, progress, done) = (app.clone(), target.clone(), progress.clone(), done.clone());
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if done.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = app.emit("scan-progress", json!({ "target": target, "count": progress.load(Ordering::Relaxed) }));
                }
            });
        }
        let excl = st.settings.read().unwrap().exclusions.clone();
        let result: R<(String, Value)> = if let Some(d) = target.strip_prefix("caches:") {
            agent::oneshot(d, json!({ "cmd": "caches" })).map(|v| (target.clone(), v))
        } else if let Some(d) = target.strip_prefix("wsl:") {
            agent::oneshot(d, json!({ "cmd": "du", "path": "/" })).map(|v| (format!("scan:{target}"), v))
        } else {
            let used = crate::winsys::volumes().into_iter().find(|v| v.mount == target).map(|v| v.total - v.free).unwrap_or(0);
            Ok((format!("scan:{target}"), scan::scan(Path::new(&target), used / scan::MAP_CELLS, &excl, &progress)))
        };
        done.store(true, Ordering::Relaxed);
        let err = match &result {
            Ok((key, v)) => {
                let _ = history::save_scan(&st.db.lock().unwrap(), key, v);
                None
            }
            Err(e) => Some(e.clone()),
        };
        st.scanning.lock().unwrap().remove(&target);
        let _ = app.emit("scan-done", json!({ "target": target, "error": err }));
    });
}

#[tauri::command]
pub fn scan(app: AppHandle, target: String) {
    start_scan(app, target)
}

/// Scans one folder on demand, when the file map zooms into a folder the stored scan merged. Not saved.
/// `size` is the folder's known size: the zoomed map draws it on the whole area.
#[tauri::command]
pub async fn scan_dir(app: AppHandle, distro: Option<String>, path: String, size: u64) -> R<Value> {
    let min = size / scan::MAP_CELLS;
    blocking(app, move |st| match distro {
        Some(d) => agent::oneshot(&d, json!({ "cmd": "du", "path": path, "min": min })),
        None => {
            let excl = st.settings.read().unwrap().exclusions.clone();
            Ok(scan::scan(Path::new(&path), min, &excl, &AtomicU64::new(0)))
        }
    })
    .await
}

#[tauri::command]
pub fn scanning(st: tauri::State<State>) -> Vec<String> {
    st.scanning.lock().unwrap().iter().cloned().collect()
}

#[tauri::command]
pub fn get_scan(st: tauri::State<State>, key: String) -> Option<Value> {
    history::get_scan(&st.db.lock().unwrap(), &key).map(|(ts, v)| json!({ "ts": ts, "data": v }))
}

// ---------- AI ----------

#[tauri::command]
pub async fn ai_ollama_models(url: String) -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || ai::ollama_models(&url)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn ai_has_key(provider: String) -> bool {
    provider == "ollama" || ai::has_key(&provider)
}

#[tauri::command]
pub fn ai_set_key(provider: String, key: String) -> R<()> {
    ai::set_key(&provider, key.trim())
}

#[tauri::command]
pub async fn ai_preview(app: AppHandle) -> R<Value> {
    blocking(app, |st| {
        let cfg = st.settings.read().unwrap().ai.clone();
        Ok(ai::payload(st, &cfg))
    })
    .await
}

/// One message to the assistant: runs its tool loop, returns events (text, tool, plan).
#[tauri::command]
pub async fn ai_chat(app: AppHandle, text: String) -> R<Value> {
    tauri::async_runtime::spawn_blocking(move || ai::chat(&app.state::<State>(), &text)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn ai_usage(st: tauri::State<State>, secs: i64) -> R<Vec<Value>> {
    history::ai_usage(&st.db.lock().unwrap(), secs).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn ai_reset(st: tauri::State<State>) {
    ai::reset(&st)
}

/// Runs plan items. `approved`: the user clicked to run them; otherwise only what the autonomy allows runs.
/// `declined` ids are only reported to the model.
#[tauri::command]
pub async fn ai_execute(app: AppHandle, ids: Vec<String>, approved: bool, declined: Vec<String>) -> R<Vec<Value>> {
    let h = app.clone();
    let r = blocking(app, move |st| {
        let cfg = st.settings.read().unwrap().ai.clone();
        let res = tools::run_offers(st, &ids, "ai", |o| {
            if !approved && tools::needs_confirm(&cfg, &o["action"]) { Err("needs the user's approval".into()) } else { Ok(()) }
        });
        let mut note: Vec<String> = res.iter().map(|r| match r["ok"].as_bool() {
            Some(true) => format!("done {} ({})", r["id"], ai::human_bytes(r["measured"].as_u64().or(r["estimated"].as_u64()).unwrap_or(0))),
            _ => format!("failed {}: {}", r["id"], r["error"].as_str().unwrap_or("")),
        }).collect();
        note.extend(declined.iter().map(|d| format!("declined by the user {d}")));
        if !note.is_empty() {
            ai::add_note(st, note.join("; "));
        }
        Ok(res)
    })
    .await;
    let _ = h.emit("journal", ());
    let _ = h.emit("settings-changed", ()); // priorities
    r
}

/// CPU priority of a Windows app: first | slow | normal. The Cancel button of the assistant's plan.
#[tauri::command]
pub fn set_priority(app: AppHandle, st: tauri::State<State>, name: String, to: String) -> R<()> {
    tools::set_priority(&st, &name, &to)?;
    ai::add_note(&st, format!("cancelled by the user: the CPU priority of {name} is back to {to}"));
    let _ = app.emit("settings-changed", ());
    Ok(())
}

#[tauri::command]
pub fn mcp_info(st: tauri::State<State>) -> Value {
    let port = st.settings.read().unwrap().mcp.port;
    let url = format!("http://127.0.0.1:{port}/mcp");
    let token = crate::mcp::token();
    json!({
        "url": url, "token": token, "status": crate::mcp::STATUS.lock().unwrap().clone(),
        "command": format!("claude mcp add --transport http --scope user devres {url} --header \"Authorization: Bearer {token}\""),
    })
}

#[tauri::command]
pub fn mcp_regen_token() -> String {
    crate::mcp::regen_token()
}

#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Everything the app picker offers: the Start menu and what runs now.
#[tauri::command]
pub async fn apps_list() -> R<Value> {
    tauri::async_runtime::spawn_blocking(|| {
        let installed = crate::apps::installed();
        json!({ "running": crate::apps::running(&installed), "installed": installed })
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------- usage profiles ----------

#[tauri::command]
pub fn profiles_state(st: tauri::State<State>) -> Value {
    profiles::state(&st)
}

/// What switching to `id` ("" = no profile) would do now.
#[tauri::command]
pub async fn profile_plan(app: AppHandle, id: String) -> R<Vec<profiles::Step>> {
    blocking(app, move |st| profiles::plan(st, &id)).await
}

/// Runs the steps the user kept in the preview.
#[tauri::command]
pub async fn profile_run(app: AppHandle, id: String, keys: Vec<String>) -> R<Value> {
    let h = app.clone();
    let r = blocking(app, move |st| profiles::run(st, &id, Some(&keys))).await;
    profiles::refresh(&h);
    r
}

/// Profile chosen in the tray or by shortcut, whose preview must open.
#[tauri::command]
pub fn profile_pending(st: tauri::State<State>) -> Option<String> {
    st.pending_profile.lock().unwrap().take()
}

/// Page a clicked notification must open.
#[tauri::command]
pub fn page_pending(st: tauri::State<State>) -> Option<String> {
    st.pending_page.lock().unwrap().take()
}

// ---------- installed programs ----------

/// refresh = false returns the last list when there is one (fast page load).
/// The first time, folder sizes are measured in the background and "programs-updated" carries the new list.
#[tauri::command]
pub async fn programs_list(app: AppHandle, refresh: bool) -> R<Value> {
    let h = app.clone();
    blocking(app, move |st| {
        let c = programs::cached(st);
        let v = if refresh || c.is_null() { programs::compute(st) } else { c };
        if !programs::measured_once(st) && !programs::MEASURING.swap(true, Ordering::Relaxed) {
            let _ = h.emit("programs-measuring", true);
            std::thread::spawn(move || {
                let st = h.state::<State>();
                let _ = programs::measure(&st, None);
                programs::MEASURING.store(false, Ordering::Relaxed);
                let _ = h.emit("programs-measuring", false);
                let _ = h.emit("programs-updated", programs::compute(&st));
            });
        }
        Ok(v)
    })
    .await
}

#[tauri::command]
pub async fn program_icons() -> R<HashMap<String, crate::icons::Icon>> {
    tauri::async_runtime::spawn_blocking(programs::icons).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn programs_measure(app: AppHandle, keys: Option<Vec<String>>) -> R<Value> {
    blocking(app, move |st| {
        programs::measure(st, keys)?;
        Ok(programs::compute(st))
    })
    .await
}

#[tauri::command]
pub async fn programs_prefetch(app: AppHandle) -> R<Value> {
    blocking(app, |st| {
        programs::read_prefetch(st)?;
        Ok(programs::compute(st))
    })
    .await
}

#[tauri::command]
pub async fn program_uninstall(app: AppHandle, key: String) -> R<Value> {
    blocking(app, move |st| {
        let r = programs::uninstall(st, &key);
        if let Err(e) = &r {
            crate::applog::write("ERROR", "uninstall", &format!("{key}: {e}"));
        }
        r
    })
    .await
}

#[tauri::command]
pub async fn program_trash_leftover(app: AppHandle, path: String) -> R<()> {
    blocking(app, move |_| programs::trash_leftover(&path)).await
}

#[tauri::command]
pub async fn restore_point(app: AppHandle) -> R<()> {
    blocking(app, |_| crate::elevated::restore_point()).await
}

#[tauri::command]
pub async fn winget_check(app: AppHandle) -> R<Vec<Value>> {
    blocking(app, |st| programs::winget_check(st)).await
}

#[tauri::command]
pub async fn winget_upgrade(app: AppHandle, id: String) -> R<String> {
    blocking(app, move |st| {
        let r = programs::winget_upgrade(st, &id);
        if let Err(e) = &r {
            crate::applog::write("ERROR", "winget", &format!("{id}: {e}"));
        }
        r
    })
    .await
}
