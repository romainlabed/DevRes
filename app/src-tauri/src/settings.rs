use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Modules {
    pub ram_windows: bool,
    pub ram_wsl: bool,
    pub docker: bool,
    pub storage: bool,
    pub programs: bool,
}
impl Default for Modules {
    fn default() -> Self {
        Self { ram_windows: true, ram_wsl: true, docker: true, storage: true, programs: true }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Alerts {
    pub enabled: bool,
    pub wsl_total_gb: f64,
    pub wsl_cache_gb: f64,
    pub disk_free_pct: f64,
    pub vhdx_bloat_gb: f64,
}
impl Default for Alerts {
    fn default() -> Self {
        Self { enabled: true, wsl_total_gb: 10.0, wsl_cache_gb: 8.0, disk_free_pct: 15.0, vhdx_bloat_gb: 20.0 }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Ai {
    /// claude | codex | antigravity (agents.rs)
    pub agent: String,
    /// per agent; the lists come from the agents themselves
    pub choices: HashMap<String, Choice>,
    /// what the agent may do: ask (approve everything) | auto (its own safety checks) | full (never asks)
    pub access: String,
    /// WSL distro it runs in, empty = the default one
    pub distro: String,
    /// sensitive Atlas actions that ask unless the access is full: wsl_stop, force_kill, docker_volume, duplicates
    pub confirm: HashMap<String, bool>,
}
impl Default for Ai {
    fn default() -> Self {
        Self { agent: "claude".into(), choices: HashMap::new(), access: "auto".into(), distro: String::new(), confirm: HashMap::new() }
    }
}

/// Model and effort of an agent, empty = its own default.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Choice {
    pub model: String,
    pub effort: String,
}

impl Ai {
    pub fn choice(&self, agent: &str) -> Choice {
        self.choices.get(agent).cloned().unwrap_or_default()
    }
    /// Sensitive categories ask by default: turning one off is an explicit choice.
    pub fn always_confirm(&self, category: &str) -> bool {
        self.confirm.get(category).copied().unwrap_or(true)
    }
}

/// Installed programs page, its cleanup rule and its uninstall safety switches.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Programs {
    /// show updates and system components
    pub show_system: bool,
    /// critical components (system, drivers, WSL, DevRes, WebView2) can be uninstalled
    pub allow_critical: bool,
    /// read C:\Windows\Prefetch (needs admin, on demand) for the last use
    pub prefetch: bool,
    pub candidates: bool,
    pub idle_days: u32,
    pub min_size_gb: f64,
    /// "used recently" warning before an uninstall
    pub recent_days: u32,
    pub toolchains: bool,
    pub winget: bool,
    /// manual | auto (at launch, then every 6 h) | daily | weekly
    pub winget_every: String,
    /// "manual" used to be the default: set once to move those settings to "auto"
    pub winget_auto_set: bool,
    /// QuietUninstallString or msiexec /qn when available
    pub quiet: bool,
    pub restore_point: bool,
    pub leftovers: bool,
}
impl Default for Programs {
    fn default() -> Self {
        Self {
            show_system: false, allow_critical: false, prefetch: false, candidates: true, idle_days: 90, min_size_gb: 1.0,
            recent_days: 7, toolchains: true, winget: true, winget_every: "auto".into(), winget_auto_set: false, quiet: false,
            restore_point: true, leftovers: true,
        }
    }
}

/// Apps without a window that keep the CPU busy, and priority rules (lowercase names, without .exe).
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Cpu {
    /// % of the whole machine
    pub hog_pct: f64,
    pub hog_minutes: u32,
    /// % of the machine from which a program gets its own band in the CPU chart
    pub chart_pct: f64,
    /// apps never reported (lowercase names)
    pub hog_ignored: Vec<String>,
    /// always go first (high priority)
    pub protect: Vec<String>,
    /// give way while the CPU is saturated
    pub slow: Vec<String>,
}
impl Default for Cpu {
    fn default() -> Self {
        Self { hog_pct: 5.0, hog_minutes: 10, chart_pct: 2.0, hog_ignored: Vec::new(), protect: Vec::new(), slow: Vec::new() }
    }
}

/// Local MCP server (HTTP on 127.0.0.1) for coding agents such as Claude Code.
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Mcp {
    pub enabled: bool,
    pub port: u16,
    /// off = read-only tools only
    pub actions: bool,
}
impl Default for Mcp {
    fn default() -> Self {
        // below the Linux ephemeral range: WSL mirrored networking reserves those ports on Windows too
        Self { enabled: false, port: 28417, actions: true }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    /// system | light | dark
    pub theme: String,
    /// main and second colour of the app, #rrggbb
    pub accent: [String; 2],
    /// behind the cards: neutral | tint | contrast
    pub backdrop: String,
    /// keep collecting when the window is closed (tray)
    pub background: bool,
    pub autostart: bool,
    pub start_minimized: bool,
    pub interval_fg_ms: u64,
    pub interval_bg_ms: u64,
    /// how often the process list behind the charts is recorded (never faster than the collection itself)
    pub proc_history_secs: u64,
    pub modules: Modules,
    /// volume mount point ("C:\\") or "wsl:<distro>" -> off | free | scheduled | manual
    pub scan_modes: HashMap<String, String>,
    pub scan_every_hours: u64,
    pub exclusions: Vec<String>,
    pub alerts: Alerts,
    pub retention_days: u32,
    pub ai: Ai,
    pub mcp: Mcp,
    pub programs: Programs,
    pub cpu: Cpu,
    pub profiles: Vec<crate::profiles::Profile>,
    /// automatic tasks, none by default
    pub rules: Vec<crate::rules::Rule>,
    /// cleanup suggestions the user chose to never see again (candidate ids)
    pub ignored: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "fr".into(),
            theme: "system".into(),
            accent: ["#7c5cff".into(), "#22d3ee".into()],
            backdrop: "neutral".into(),
            background: true,
            autostart: true,
            start_minimized: false,
            interval_fg_ms: 2000,
            interval_bg_ms: 30000,
            proc_history_secs: 10,
            modules: Modules::default(),
            scan_modes: HashMap::new(),
            scan_every_hours: 24,
            exclusions: vec!["C:\\Windows\\WinSxS".into(), "C:\\$Recycle.Bin".into()],
            alerts: Alerts::default(),
            retention_days: 90,
            ai: Ai::default(),
            mcp: Mcp::default(),
            programs: Programs::default(),
            cpu: Cpu::default(),
            profiles: Vec::new(),
            rules: Vec::new(),
            ignored: Vec::new(),
        }
    }
}

impl Settings {
    pub fn scan_mode(&self, target: &str) -> &str {
        self.scan_modes.get(target).map(String::as_str).unwrap_or("manual")
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join("settings.json")
}

pub fn load(dir: &Path) -> Settings {
    let mut s: Settings = std::fs::read_to_string(path(dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    if !s.programs.winget_auto_set {
        s.programs.winget_auto_set = true;
        if s.programs.winget_every == "manual" {
            s.programs.winget_every = "auto".into();
        }
    }
    s
}

pub fn save(dir: &Path, s: &Settings) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join("settings.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path(dir)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn old_manual_winget_setting_moves_to_auto_once() {
        let dir = std::env::temp_dir().join(format!("devres-settings-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(super::path(&dir), r#"{"programs":{"winget_every":"manual"}}"#).unwrap();
        assert_eq!(super::load(&dir).programs.winget_every, "auto");
        // once migrated, a deliberate "manual" stays
        std::fs::write(super::path(&dir), r#"{"programs":{"winget_every":"manual","winget_auto_set":true}}"#).unwrap();
        assert_eq!(super::load(&dir).programs.winget_every, "manual");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
