//! Tauri commands called by the UI. Every destructive one is confirmed in the UI first.

use crate::collector::State;
use crate::settings::Settings;
use crate::{agent, ai, candidates, docker, elevated, history, scan, settings, wsl};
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
    *st.settings.write().unwrap() = new;
    st.wake();
    Ok(())
}

#[tauri::command]
pub fn history(st: tauri::State<State>, secs: i64) -> R<Vec<Value>> {
    history::samples(&st.db.lock().unwrap(), secs).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_candidates(app: AppHandle) -> R<Value> {
    blocking(app, |st| Ok(candidates::compute(st))).await
}

#[tauri::command]
pub fn log_cleanup(st: tauri::State<State>, kind: String, label: String, gain: u64) -> R<()> {
    history::add_cleanup(&st.db.lock().unwrap(), &kind, &label, gain).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cleanups(st: tauri::State<State>, secs: i64) -> R<Vec<Value>> {
    history::cleanups(&st.db.lock().unwrap(), secs).map_err(|e| e.to_string())
}

// ---------- WSL ----------

#[tauri::command]
pub async fn drop_caches(app: AppHandle, level: u8) -> R<()> {
    blocking(app, move |st| {
        let d = wsl::list().into_iter().find(|d| d.running && d.version == 2).ok_or("no running WSL2 distro")?;
        st.pool.call(&d.name, json!({ "cmd": "drop_caches", "level": level })).map(|_| ())
    })
    .await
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
    blocking(app, move |st| {
        if wsl::list().iter().any(|d| d.name == distro && d.running) {
            st.pool.retain(&[]);
            wsl::terminate(&distro)?;
        }
        wsl::set_sparse(&distro, on)
    })
    .await
}

#[tauri::command]
pub async fn fstrim(app: AppHandle, distro: String) -> R<String> {
    blocking(app, move |st| {
        wsl::validate(&distro)?;
        let v = st.pool.call(&distro, json!({ "cmd": "fstrim" }))?;
        Ok(v["output"].as_str().unwrap_or("").to_string())
    })
    .await
}

#[tauri::command]
pub async fn compact_vhdx(app: AppHandle, path: String) -> R<Value> {
    blocking(app, move |st| {
        let v = wsl::vhdx_list().into_iter().find(|v| v.path.eq_ignore_ascii_case(&path)).ok_or("unknown virtual disk")?;
        st.pool.retain(&[]);
        wsl::shutdown()?;
        std::thread::sleep(std::time::Duration::from_secs(3));
        let out = elevated::compact(&v.path)?;
        let after = wsl::allocated_size(Path::new(&v.path)).unwrap_or(0);
        Ok(json!({ "before": v.allocated, "after": after, "output": out }))
    })
    .await
}

#[tauri::command]
pub async fn systemctl(app: AppHandle, distro: String, unit: String, action: String) -> R<String> {
    blocking(app, move |st| {
        let v = st.pool.call(&distro, json!({ "cmd": "systemctl", "unit": unit, "action": action }))?;
        Ok(v["output"].as_str().unwrap_or("").to_string())
    })
    .await
}

#[tauri::command]
pub async fn kill_process(app: AppHandle, distro: String, pid: i64, force: bool) -> R<()> {
    blocking(app, move |st| st.pool.call(&distro, json!({ "cmd": "kill", "pid": pid, "force": force })).map(|_| ())).await
}

#[tauri::command]
pub async fn clean_path(app: AppHandle, distro: String, path: String) -> R<u64> {
    blocking(app, move |st| {
        let v = st.pool.call(&distro, json!({ "cmd": "clean", "path": path }))?;
        // drop it from the cached cache list
        let db = st.db.lock().unwrap();
        let key = format!("caches:{distro}");
        if let Some((_, list)) = history::get_scan(&db, &key) {
            let kept: Vec<Value> = list.as_array().cloned().unwrap_or_default().into_iter().filter(|c| c["path"] != path).collect();
            let _ = history::save_scan(&db, &key, &Value::Array(kept));
        }
        Ok(v["freed"].as_u64().unwrap_or(0))
    })
    .await
}

// ---------- Docker ----------

#[tauri::command]
pub async fn docker_action(app: AppHandle, engine: String, kind: String, id: String, op: String) -> R<String> {
    blocking(app, move |st| {
        let e = st.engines.read().unwrap().iter().find(|e| e.id == engine).cloned().ok_or("unknown engine")?;
        let r = docker::action(&e.transport, &st.pool, &kind, &id, &op);
        if kind != "container" || op == "remove" {
            crate::collector::refresh_docker_df(st);
        }
        r
    })
    .await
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

fn protected(p: &Path) -> bool {
    let s = p.display().to_string().to_lowercase();
    p.parent().is_none()
        || p.components().count() <= 3
        || std::env::var("USERPROFILE").is_ok_and(|h| s.trim_end_matches('\\') == h.to_lowercase())
        || ["\\windows", "\\program files", "\\programdata", "\\$recycle.bin", "\\system volume information"]
            .iter()
            .any(|x| s.get(2..).is_some_and(|rest| rest.starts_with(x)))
        || s.ends_with(".vhdx")
}

#[tauri::command]
pub async fn trash_path(app: AppHandle, path: String) -> R<()> {
    blocking(app, move |_| {
        let p = Path::new(&path);
        if !p.is_absolute() || !p.exists() || protected(p) {
            return Err("refused: protected or missing path".into());
        }
        trash::delete(p).map_err(|e| e.to_string())
    })
    .await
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

#[tauri::command]
pub async fn ai_analyze(app: AppHandle) -> R<Value> {
    blocking(app, |st| {
        let s = st.settings.read().unwrap().clone();
        ai::analyze(st, &s.ai, &s.language)
    })
    .await
}

#[tauri::command]
pub fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn protects_system_paths() {
        use std::path::Path;
        assert!(super::protected(Path::new("C:\\")));
        assert!(super::protected(Path::new("C:\\Users")));
        assert!(super::protected(Path::new("C:\\Windows\\Temp\\x")));
        assert!(super::protected(Path::new("D:\\vm\\disk.vhdx")));
        assert!(!super::protected(Path::new("C:\\Users\\me\\Downloads\\big.iso")));
    }
}
