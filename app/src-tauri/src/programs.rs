//! Installed programs (the Windows "Apps" list): registry entries and Store packages, with size, install date,
//! last use, who depends on whom, risk of removing them, toolchain duplicates and winget updates.
//! Uninstalling only runs from the DevRes window (never from the AI or MCP): the key is checked again here.

use crate::collector::State;
use crate::{applog, elevated, history, tools, util};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use winreg::enums::*;
use winreg::RegKey;

type R<T> = Result<T, String>;
const DAY: i64 = 86400;
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Serialize, Clone, Default)]
pub struct Program {
    pub key: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    /// win32 | store
    pub source: &'static str,
    /// machine | user
    pub scope: &'static str,
    pub installed: Option<i64>,
    /// registry (InstallDate) | key (registry key last write) | store
    pub installed_src: &'static str,
    pub estimated: u64,
    pub location: Option<String>,
    pub uninstall: Option<String>,
    pub quiet: Option<String>,
    /// MSI product code
    pub msi: Option<String>,
    pub system: bool,
    pub no_remove: bool,
    pub update: bool,
    /// registry key of the program this one belongs to (updates, components)
    pub parent: Option<String>,
    pub family: Option<String>,
    pub framework: bool,
    #[serde(skip)]
    deps: Vec<String>,
    /// icon source: "file[,index]" or a logo .png
    #[serde(skip)]
    icon: Option<String>,
}

/// Installers write junk dates (Discord: 2029): a date in the future is dropped.
fn not_future(ts: i64) -> Option<i64> {
    (ts <= history::now() + DAY).then_some(ts)
}

fn filetime_unix(ft: u64) -> i64 {
    (ft / 10_000_000) as i64 - 11_644_473_600
}

fn env(k: &str) -> String {
    std::env::var(k).unwrap_or_default()
}

// ---------- reading ----------

/// "C:\x\app.exe,0" / "\"C:\x\un.exe\" /S" → C:\x\app.exe
fn exe_of(s: &str) -> Option<String> {
    split_cmd(s).map(|(e, _)| e.split(',').next().unwrap_or(&e).trim().to_string()).filter(|e| !e.is_empty())
}

/// Command line → (program, arguments).
fn split_cmd(c: &str) -> Option<(String, String)> {
    let c = c.trim();
    if c.is_empty() {
        return None;
    }
    if let Some(rest) = c.strip_prefix('"') {
        let (exe, args) = rest.split_once('"').unwrap_or((rest, ""));
        return Some((exe.to_string(), args.trim().to_string()));
    }
    let low = c.to_ascii_lowercase();
    if let Some(i) = low.find(".exe") {
        return Some((c[..i + 4].to_string(), c[i + 4..].trim().to_string()));
    }
    let (e, a) = c.split_once(' ').unwrap_or((c, ""));
    Some((e.to_string(), a.trim().to_string()))
}

/// Shared folders that are never one program's own (Program Files, AppData, System32…).
fn shared_folder(p: &Path) -> bool {
    let s = p.display().to_string().trim_end_matches('\\').to_lowercase();
    if p.components().count() <= 2 || s.contains("\\windows\\installer") || s.contains("package cache") || s.contains("\\windowsapps") && p.components().count() <= 4 {
        return true;
    }
    let windir = env("windir");
    let roots = [
        env("ProgramW6432"), env("ProgramFiles(x86)"), env("ProgramData"), windir.clone(), format!("{windir}\\System32"), format!("{windir}\\SysWOW64"),
        env("LOCALAPPDATA"), env("APPDATA"), env("USERPROFILE"), format!("{}\\Programs", env("LOCALAPPDATA")),
        env("CommonProgramW6432"), env("CommonProgramFiles(x86)"), format!("{}\\Microsoft", env("LOCALAPPDATA")),
    ];
    roots.iter().any(|r| !r.is_empty() && r.trim_end_matches('\\').to_lowercase() == s)
}

/// The program's own folder: InstallLocation, else the folder of its icon or uninstaller.
fn location(loc: Option<String>, icon: Option<&str>, uninstall: Option<&str>) -> Option<String> {
    let from_file = |f: Option<&str>| {
        let e = exe_of(f?)?;
        let l = e.to_lowercase();
        if l.contains("msiexec") || l.contains("\\installer\\") || l.contains("\\system32\\") {
            return None;
        }
        Path::new(&e).parent().map(|p| p.display().to_string())
    };
    let cand = loc.map(|l| l.trim_matches('"').trim_end_matches('\\').to_string()).filter(|l| !l.is_empty()).or_else(|| from_file(icon)).or_else(|| from_file(uninstall))?;
    let p = PathBuf::from(&cand);
    (p.is_absolute() && p.is_dir() && !shared_folder(&p)).then_some(cand)
}

fn is_guid(s: &str) -> bool {
    s.len() == 38 && s.starts_with('{') && s.ends_with('}') && s[1..37].chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn read_registry() -> Vec<Program> {
    let mut out: Vec<Program> = Vec::new();
    let mut seen = HashSet::new();
    let views = [(HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY, "hklm64", "machine"), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY, "hklm32", "machine"), (HKEY_CURRENT_USER, 0, "hkcu", "user")];
    for (hive, flag, tag, scope) in views {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(UNINSTALL, KEY_READ | flag) else { continue };
        for sub in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey_with_flags(&sub, KEY_READ | flag) else { continue };
            let s = |n: &str| k.get_value::<String, _>(n).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
            let d = |n: &str| k.get_value::<u32, _>(n).unwrap_or(0);
            let Some(name) = s("DisplayName") else { continue };
            let version = s("DisplayVersion").unwrap_or_default();
            if !seen.insert((name.to_lowercase(), version.clone(), scope)) {
                continue; // same product in both registry views
            }
            let uninstall = s("UninstallString");
            let installed = s("InstallDate")
                .filter(|v| v.len() == 8 && v.chars().all(|c| c.is_ascii_digit()))
                .and_then(|v| crate::candidates::parse_rfc3339(&format!("{}-{}-{}T00:00:00Z", &v[0..4], &v[4..6], &v[6..8])))
                .and_then(not_future);
            let written = k.query_info().ok().map(|m| {
                let ft = &*m.last_write_time;
                filetime_unix(((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64)
            }).and_then(not_future);
            let msi = if d("WindowsInstaller") == 1 && is_guid(&sub) {
                Some(sub.clone())
            } else {
                uninstall.as_deref().filter(|u| u.to_lowercase().contains("msiexec")).and_then(|u| u.find('{').map(|i| u[i..].chars().take(38).collect::<String>())).filter(|g| is_guid(g))
            };
            let release = s("ReleaseType").unwrap_or_default().to_lowercase();
            let icon = s("DisplayIcon");
            out.push(Program {
                key: format!("{tag}:{sub}"),
                location: location(s("InstallLocation"), icon.as_deref(), uninstall.as_deref()),
                name,
                publisher: s("Publisher").unwrap_or_default(),
                version,
                source: "win32",
                scope,
                installed: installed.or(written),
                installed_src: if installed.is_some() { "registry" } else { "key" },
                estimated: d("EstimatedSize") as u64 * 1024,
                quiet: s("QuietUninstallString"),
                uninstall: if d("NoRemove") == 1 { None } else { uninstall },
                msi,
                system: d("SystemComponent") == 1,
                no_remove: d("NoRemove") == 1,
                update: s("ParentKeyName").is_some() || ["update", "hotfix", "security update", "service pack"].contains(&release.as_str()),
                parent: s("ParentKeyName").map(|p| format!("{tag}:{p}")),
                icon,
                ..Default::default()
            });
        }
    }
    out
}

fn read_store() -> Vec<Program> {
    use windows::core::HSTRING;
    use windows::ApplicationModel::PackageSignatureKind;
    use windows::Management::Deployment::PackageManager;
    let Ok(pm) = PackageManager::new() else { return vec![] };
    let Ok(list) = pm.FindPackagesByUserSecurityId(&HSTRING::new()) else { return vec![] };
    let mut out = Vec::new();
    for p in list {
        if p.IsResourcePackage().unwrap_or(true) || p.IsBundle().unwrap_or(false) {
            continue;
        }
        let Ok(id) = p.Id() else { continue };
        let full = id.FullName().map(|s| s.to_string()).unwrap_or_default();
        let name = p.DisplayName().map(|s| s.to_string()).ok().filter(|s| !s.is_empty() && !s.starts_with("ms-resource:"))
            .unwrap_or_else(|| id.Name().map(|s| s.to_string()).unwrap_or_default());
        let deps = p.Dependencies().map(|d| d.into_iter().filter_map(|x| x.Id().and_then(|i| i.FullName()).ok().map(|s| format!("store:{s}"))).collect()).unwrap_or_default();
        out.push(Program {
            key: format!("store:{full}"),
            name,
            publisher: p.PublisherDisplayName().map(|s| s.to_string()).unwrap_or_default(),
            version: id.Version().map(|v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision)).unwrap_or_default(),
            source: "store",
            scope: "user",
            installed: p.InstalledDate().ok().map(|d| filetime_unix(d.UniversalTime as u64)).filter(|t| *t > 0),
            installed_src: "store",
            location: p.InstalledPath().ok().map(|s| s.to_string()),
            uninstall: Some(full.clone()),
            system: p.SignatureKind().map(|k| k == PackageSignatureKind::System).unwrap_or(false),
            family: id.FamilyName().ok().map(|s| s.to_string().to_lowercase()),
            framework: p.IsFramework().unwrap_or(false),
            deps,
            icon: p.Logo().and_then(|u| u.RawUri()).ok().map(|u| u.to_string()).and_then(|u| u.strip_prefix("file:///").map(|f| crate::icons::unescape(f).replace('/', "\\"))),
            ..Default::default()
        });
    }
    out
}

pub fn read_all() -> Vec<Program> {
    let mut v = read_registry();
    v.extend(read_store());
    v
}

// ---------- last use ----------

fn rot13(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'a'..='z' => (((c as u8 - b'a') + 13) % 26 + b'a') as char,
            'A'..='Z' => (((c as u8 - b'A') + 13) % 26 + b'A') as char,
            _ => c,
        })
        .collect()
}

/// UserAssist names start with a known-folder GUID instead of the folder.
fn expand_known(s: &str) -> String {
    const KF: &[(&str, &str)] = &[
        ("{6D809377-6AF0-444B-8957-A3773F02200E}", "ProgramW6432"),
        ("{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}", "ProgramFiles(x86)"),
        ("{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}", "LOCALAPPDATA"),
        ("{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}", "APPDATA"),
        ("{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}", "ProgramData"),
        ("{F38BF404-1D43-42F2-9305-67DE0B28FC23}", "windir"),
    ];
    for (g, var) in KF {
        if s.len() > g.len() && s[..g.len()].eq_ignore_ascii_case(g) {
            return format!("{}{}", env(var), &s[g.len()..]);
        }
    }
    s.to_string()
}

#[derive(Default)]
struct UserAssist {
    /// lowercase executable path → last run
    paths: Vec<(String, i64)>,
    /// Store package family → last run
    aumid: HashMap<String, i64>,
    /// normalized shortcut name → last run
    lnk: HashMap<String, i64>,
}

/// Programs started from the Start menu or Explorer, with their last run (per user, kept by Windows).
fn userassist() -> UserAssist {
    let mut ua = UserAssist::default();
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist") else { return ua };
    for guid in root.enum_keys().flatten() {
        let Ok(c) = root.open_subkey(format!("{guid}\\Count")) else { continue };
        for (n, v) in c.enum_values().flatten() {
            if v.bytes.len() < 68 {
                continue;
            }
            let ft = u64::from_le_bytes(v.bytes[60..68].try_into().unwrap());
            if ft == 0 {
                continue;
            }
            let ts = filetime_unix(ft);
            let name = expand_known(&rot13(&n));
            let low = name.to_lowercase();
            if let Some((fam, _)) = low.split_once('!').filter(|_| !low.contains('\\')) {
                let e = ua.aumid.entry(fam.to_string()).or_default();
                *e = (*e).max(ts);
            } else if low.ends_with(".lnk") {
                let stem = Path::new(&low).file_stem().map(|s| norm(&s.to_string_lossy())).unwrap_or_default();
                let e = ua.lnk.entry(stem).or_default();
                *e = (*e).max(ts);
            } else {
                ua.paths.push((low, ts));
            }
        }
    }
    ua
}

fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Display name without version numbers, architecture and parentheses: "Foo 2.1 (x64)" → "Foo".
pub fn clean_name(name: &str) -> String {
    let mut s = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1i32).max(0),
            _ if depth == 0 => s.push(c),
            _ => {}
        }
    }
    let words: Vec<&str> = s.split_whitespace().filter(|w| !(w.chars().any(|c| c.is_ascii_digit()) && w.contains('.')) && !["x64", "x86", "-", "64-bit", "32-bit"].contains(&w.to_lowercase().as_str())).collect();
    words.join(" ").trim_matches(|c: char| c == '-' || c.is_whitespace()).to_string()
}

/// .exe file names in a folder and one level below (for Prefetch, which only knows names).
fn exe_names(loc: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(loc).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().to_lowercase();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            for e2 in std::fs::read_dir(e.path()).into_iter().flatten().flatten().take(200) {
                let n2 = e2.file_name().to_string_lossy().to_lowercase();
                if n2.ends_with(".exe") {
                    out.push(n2);
                }
            }
        } else if n.ends_with(".exe") && !n.starts_with("unins") {
            out.push(n);
        }
    }
    out
}

// ---------- dependencies ----------

/// First "x.y" version in a name.
fn version_in(s: &str) -> Option<(u32, u32)> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|w| {
        let mut it = w.split('.');
        let (a, b) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?);
        Some((a, b))
    })
}

/// .NET shared frameworks a program provides, from its name: (framework, major, minor).
fn dotnet_provides(name: &str) -> Vec<(&'static str, u32, u32)> {
    let n = name.to_lowercase();
    if !n.starts_with("microsoft") || !n.contains(".net") && !n.contains("windows desktop runtime") {
        return vec![];
    }
    let Some((a, b)) = version_in(&n) else { return vec![] };
    let (core, asp, desk) = ("microsoft.netcore.app", "microsoft.aspnetcore.app", "microsoft.windowsdesktop.app");
    if n.contains(".net sdk") {
        vec![(core, a, b), (asp, a, b), (desk, a, b)]
    } else if n.contains("windows desktop runtime") {
        vec![(desk, a, b), (core, a, b)]
    } else if n.contains("hosting") {
        vec![(asp, a, b), (core, a, b)]
    } else if n.contains("asp.net core") {
        vec![(asp, a, b)]
    } else if n.contains(".net runtime") || n.contains(".net core runtime") || n.contains(".net core") && n.contains("runtime") {
        vec![(core, a, b)]
    } else {
        vec![]
    }
}

/// Shared frameworks required by the *.runtimeconfig.json files of a folder (two levels).
fn runtimeconfigs(loc: &Path) -> Vec<(String, u32, u32)> {
    let mut out = Vec::new();
    let mut stack = vec![(loc.to_path_buf(), 0)];
    let mut budget = 3000;
    while let Some((d, depth)) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            budget -= 1;
            if budget == 0 {
                return out;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && depth < 2 {
                stack.push((e.path(), depth + 1));
            } else if ft.is_file() && e.file_name().to_string_lossy().to_lowercase().ends_with(".runtimeconfig.json") {
                let Ok(v) = std::fs::read_to_string(e.path()).map(|t| serde_json::from_str::<Value>(&t).unwrap_or_default()) else { continue };
                let o = &v["runtimeOptions"];
                let list: Vec<Value> = o["frameworks"].as_array().cloned().unwrap_or_else(|| vec![o["framework"].clone()]);
                for f in list {
                    if let (Some(n), Some((a, b))) = (f["name"].as_str(), f["version"].as_str().and_then(version_in)) {
                        out.push((n.to_lowercase(), a, b));
                    }
                }
            }
        }
    }
    out
}

/// Kind of shared component, from the name and publisher.
fn runtime_kind(p: &Program) -> Option<&'static str> {
    let n = p.name.to_lowercase();
    let pubr = p.publisher.to_lowercase();
    if p.framework {
        Some("framework")
    } else if n.contains("webview2") {
        Some("webview2")
    } else if n.contains("visual c++") && (n.contains("redistributable") || n.contains("runtime")) {
        Some("vcredist")
    } else if !dotnet_provides(&p.name).is_empty() {
        Some("dotnet")
    } else if n.contains("directx") || n.contains("physx") || n.contains("vulkan run") || n.contains("openal") || n.contains("odbc driver") || n.contains("ole db driver") {
        Some("shared")
    } else if (pubr.contains("nvidia") || pubr.contains("intel") || pubr.contains("advanced micro devices") || pubr.contains("amd") || pubr.contains("realtek"))
        && ["driver", "pilote", "graphics", "audio", "chipset", "physx", "hd audio"].iter().any(|k| n.contains(k))
    {
        Some("driver")
    } else {
        None
    }
}

/// Developer toolchain family, for "several versions installed".
fn toolchain(p: &Program) -> Option<&'static str> {
    let n = p.name.to_lowercase();
    if n.contains("updater") || n.contains("launcher") || n.contains("documentation") {
        return None;
    }
    if n.contains("jdk") || n.contains("java(tm) se development kit") || n.contains("openjdk") || n.contains("temurin") || n.contains("zulu") || n.contains("corretto") || n.starts_with("java ") && n.contains("update") {
        Some("Java")
    } else if n.starts_with("microsoft .net sdk") {
        Some(".NET SDK")
    } else if n.starts_with("python 3.") || n.starts_with("python 2.") {
        Some("Python")
    } else if n == "node.js" {
        Some("Node.js")
    } else if n.starts_with("unity 20") || n.starts_with("unity 6") {
        Some("Unity")
    } else if n.starts_with("visual studio") && ["community", "professional", "enterprise"].iter().any(|k| n.contains(k)) {
        Some("Visual Studio")
    } else if n.starts_with("android studio") {
        Some("Android Studio")
    } else if n.starts_with("go programming language") {
        Some("Go")
    } else {
        None
    }
}

fn version_key(v: &str) -> Vec<u64> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).map(|x| x.parse().unwrap_or(0)).collect()
}

// ---------- the list ----------

fn sizes(st: &State) -> HashMap<String, u64> {
    history::get_scan(&st.db.lock().unwrap(), "programs:sizes")
        .and_then(|(_, v)| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

/// Everything the page shows. Saved as scan "programs" for the cleanup rule and the AI.
pub fn compute(st: &State) -> Value {
    let s = st.settings.read().unwrap().clone();
    let pc = &s.programs;
    let now = history::now();
    let list = read_all();
    let measured = sizes(st);
    let ((exes, since), prefetch) = {
        let db = st.db.lock().unwrap();
        let pf = history::get_scan(&db, "prefetch");
        (history::exes(&db), pf)
    };
    let pf: HashMap<String, i64> = match (&prefetch, pc.prefetch) {
        (Some((_, v)), true) => v.as_array().into_iter().flatten().filter_map(|x| Some((x["exe"].as_str()?.to_string(), x["ts"].as_i64()?))).collect(),
        _ => HashMap::new(),
    };
    let ua = userassist();
    let snap = st.last.read().unwrap().clone();
    let distros: Vec<String> = snap["wsl"]["distros"].as_array().into_iter().flatten().filter_map(|d| d["name"].as_str().map(String::from)).filter(|n| !n.starts_with("docker-desktop")).collect();
    let docker_counts = {
        let (mut c, mut i, mut v) = (0, 0, 0);
        for e in snap["docker"]["engines"].as_array().into_iter().flatten() {
            c += e["containers"].as_array().map(|a| a.len()).unwrap_or(0);
            i += e["df"]["images"].as_array().map(|a| a.len()).unwrap_or(0);
            v += e["df"]["volumes"].as_array().map(|a| a.len()).unwrap_or(0);
        }
        (c, i, v)
    };
    let rust = Path::new(&env("USERPROFILE")).join(".cargo").is_dir();

    // .NET: which runtime is the only one left for an app
    let providers: Vec<(usize, Vec<(&str, u32, u32)>)> = list.iter().enumerate().map(|(i, p)| (i, dotnet_provides(&p.name))).filter(|(_, v)| !v.is_empty()).collect();
    let mut used_by: HashMap<usize, Vec<Value>> = HashMap::new();
    for p in &list {
        if p.system || p.update || runtime_kind(p).is_some() {
            continue;
        }
        let Some(loc) = &p.location else { continue };
        let mut needs: Vec<(String, u32, u32)> = runtimeconfigs(Path::new(loc));
        needs.sort();
        needs.dedup();
        for (fw, a, b) in needs {
            // default roll-forward: same major, minor at least the requested one
            let ok: Vec<usize> = providers.iter().filter(|(_, v)| v.iter().any(|(f, x, y)| *f == fw && *x == a && *y >= b)).map(|(j, _)| *j).collect();
            for j in &ok {
                let e = used_by.entry(*j).or_default();
                if !e.iter().any(|x| x["key"] == p.key) {
                    e.push(json!({ "key": p.key, "name": p.name, "strict": ok.len() == 1, "why": format!("{fw} {a}.{b}") }));
                }
            }
        }
    }
    // Store frameworks and parents
    let index: HashMap<&str, usize> = list.iter().enumerate().map(|(i, p)| (p.key.as_str(), i)).collect();
    for p in &list {
        for d in &p.deps {
            if let Some(j) = index.get(d.as_str()) {
                used_by.entry(*j).or_default().push(json!({ "key": p.key, "name": p.name, "strict": true, "why": "store" }));
            }
        }
    }
    // a shortcut name shared by several programs ("Unity") says nothing about which one ran
    let mut clean_count: HashMap<String, usize> = HashMap::new();
    for p in &list {
        *clean_count.entry(norm(&clean_name(&p.name))).or_default() += 1;
    }
    let mut children: HashMap<&str, usize> = HashMap::new();
    for p in &list {
        if let Some(par) = &p.parent {
            *children.entry(par.as_str()).or_default() += 1;
        }
    }

    let mut items = Vec::new();
    for (i, p) in list.iter().enumerate() {
        let loc_low = p.location.as_ref().map(|l| format!("{}\\", l.to_lowercase().trim_end_matches('\\')));
        // last use: DevRes's own history, then UserAssist, then Prefetch
        let mut last: Option<(i64, &str)> = None;
        let mut bump = |t: i64, src: &'static str| {
            if last.is_none_or(|(l, _)| t > l) {
                last = Some((t, src));
            }
        };
        if let Some(l) = &loc_low {
            if let Some(t) = exes.iter().filter(|(e, _)| e.starts_with(l.as_str())).map(|(_, t)| *t).max() {
                bump(t, "devres");
            }
            if let Some(t) = ua.paths.iter().filter(|(e, _)| e.starts_with(l.as_str())).map(|(_, t)| *t).max() {
                bump(t, "userassist");
            }
            if !pf.is_empty() {
                if let Some(t) = exe_names(Path::new(p.location.as_deref().unwrap_or(""))).iter().filter_map(|n| pf.get(n)).max() {
                    bump(*t, "prefetch");
                }
            }
        }
        if let Some(t) = p.family.as_ref().and_then(|f| ua.aumid.get(f)) {
            bump(*t, "userassist");
        }
        let clean = clean_name(&p.name);
        let short = clean.strip_prefix(p.publisher.split_whitespace().next().unwrap_or("\u{0}")).map(str::trim).unwrap_or(&clean);
        for k in [norm(&p.name), norm(&clean), norm(short)] {
            if k.len() >= 3 && clean_count.get(&norm(&clean)).copied().unwrap_or(0) <= 1 {
                if let Some(t) = ua.lnk.get(&k) {
                    bump(*t, "userassist");
                }
            }
        }

        let kind = runtime_kind(p);
        let ub = used_by.remove(&i).unwrap_or_default();
        let strict = ub.iter().filter(|u| u["strict"] == true).count();
        let n = p.name.to_lowercase();
        let mut reasons: Vec<Value> = Vec::new();
        let mut add = |level: &str, code: &str, n: Value| reasons.push(json!({ "level": level, "code": code, "n": n }));
        if p.no_remove {
            add("critical", "no_remove", Value::Null);
        }
        if p.system {
            add("critical", "system", Value::Null);
        }
        if kind == Some("driver") {
            add("critical", "driver", Value::Null);
        }
        if n == "devres" {
            add("critical", "self", Value::Null);
        }
        if kind == Some("webview2") {
            add("critical", "webview2", Value::Null);
        }
        if n.contains("windows subsystem for linux") || p.family.as_deref().is_some_and(|f| f.starts_with("microsoftcorporationii.windowssubsystemforlinux")) {
            add(if distros.is_empty() { "danger" } else { "critical" }, "wsl", json!(distros.len()));
        }
        if n.starts_with("docker desktop") {
            add("danger", "docker", json!([docker_counts.0, docker_counts.1, docker_counts.2]));
        }
        if rust && (n.contains("visual studio build tools") || toolchain(p) == Some("Visual Studio")) {
            add("danger", "msvc", Value::Null);
        }
        if strict > 0 {
            add("danger", "required", json!(strict));
        } else if !ub.is_empty() {
            add("warn", "covered", json!(ub.len()));
        }
        match kind {
            Some("vcredist" | "shared" | "framework") if ub.is_empty() => add("danger", "shared", Value::Null),
            Some("dotnet") if ub.is_empty() => add("warn", "runtime", Value::Null),
            _ => {}
        }
        if let Some(c) = children.get(p.key.as_str()) {
            add("warn", "children", json!(c));
        }
        if p.parent.is_some() {
            add("warn", "part_of", Value::Null);
        }
        if let Some((t, _)) = last {
            if now - t < pc.recent_days as i64 * DAY {
                add("warn", "recent", json!((now - t) / DAY));
            }
        }
        if p.source == "win32" && p.uninstall.is_none() {
            add("critical", "no_uninstaller", Value::Null);
        }
        let rank = |l: &str| ["ok", "info", "warn", "danger", "critical"].iter().position(|x| *x == l).unwrap_or(0);
        let risk = reasons.iter().map(|r| r["level"].as_str().unwrap_or("ok")).max_by_key(|l| rank(l)).unwrap_or("ok").to_string();
        let size = measured.get(&p.key).copied();
        let mut v = serde_json::to_value(p).unwrap_or_default();
        v["size"] = json!(size.unwrap_or(p.estimated));
        v["size_measured"] = json!(size.is_some());
        v["last_used"] = json!(last.map(|l| l.0));
        v["last_used_src"] = json!(last.map(|l| l.1));
        v["used_by"] = json!(ub);
        v["depends_on"] = json!(p.deps.iter().filter_map(|d| index.get(d.as_str()).map(|j| json!({ "key": d, "name": list[*j].name }))).collect::<Vec<_>>());
        v["runtime"] = json!(kind);
        v["toolchain"] = json!(toolchain(p));
        v["hidden"] = json!(p.system || p.update || p.framework);
        v["blocked"] = json!(risk == "critical" && (!pc.allow_critical || reasons.iter().any(|r| r["code"] == "no_uninstaller" || r["code"] == "self")));
        v["risk"] = json!(risk);
        v["reasons"] = json!(reasons);
        items.push(v);
    }

    let toolchains = if pc.toolchains { toolchain_groups(&items) } else { vec![] };
    let android = if pc.toolchains { android_sdk() } else { vec![] };
    let out = json!({
        "ts": now, "items": items, "since": since, "toolchains": toolchains, "android": android,
        "prefetch_ts": prefetch.map(|p| p.0), "userassist": !ua.paths.is_empty() || !ua.lnk.is_empty(),
    });
    let _ = history::save_scan(&st.db.lock().unwrap(), "programs", &out);
    out
}

/// Families with several versions installed; the newest is the one to keep.
fn toolchain_groups(items: &[Value]) -> Vec<Value> {
    let mut by: HashMap<&str, Vec<&Value>> = HashMap::new();
    for v in items {
        if let Some(f) = v["toolchain"].as_str() {
            if v["hidden"] != true {
                by.entry(f).or_default().push(v);
            }
        }
    }
    let mut out: Vec<Value> = by
        .into_iter()
        .filter(|(_, l)| l.len() > 1)
        .map(|(f, mut l)| {
            l.sort_by_key(|v| std::cmp::Reverse(version_key(v["version"].as_str().unwrap_or(""))));
            let extra: u64 = l[1..].iter().map(|v| v["size"].as_u64().unwrap_or(0)).sum();
            json!({ "family": f, "keep": l[0]["key"], "extra": extra, "items": l.iter().map(|v| json!({
                "key": v["key"], "name": v["name"], "version": v["version"], "size": v["size"], "last_used": v["last_used"], "risk": v["risk"],
            })).collect::<Vec<_>>() })
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g["extra"].as_u64().unwrap_or(0)));
    out
}

/// Android SDK parts that pile up (system images, platforms, NDKs, build tools), when more than one.
fn android_sdk() -> Vec<Value> {
    let sdk = Path::new(&env("LOCALAPPDATA")).join("Android").join("Sdk");
    let mut out = Vec::new();
    for (kind, depth) in [("system-images", 2), ("platforms", 0), ("ndk", 0), ("build-tools", 0)] {
        let mut dirs = vec![sdk.join(kind)];
        for _ in 0..depth {
            dirs = dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.path())).collect();
        }
        let parts: Vec<PathBuf> = dirs.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.path())).collect();
        if parts.len() > 1 {
            for p in parts {
                let (size, newest) = tools::dir_stats(&p);
                let name = p.strip_prefix(&sdk).map(|r| r.display().to_string()).unwrap_or_default();
                out.push(json!({ "kind": kind, "name": name, "path": p, "size": size, "mtime": newest }));
            }
        }
    }
    out
}

/// Last computed list (or a fresh one).
pub fn cached(st: &State) -> Value {
    history::get_scan(&st.db.lock().unwrap(), "programs").map(|(_, v)| v).unwrap_or(Value::Null)
}

/// Set while a background measure runs (first visit: most installers do not declare a size).
pub static MEASURING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn measured_once(st: &State) -> bool {
    history::get_scan(&st.db.lock().unwrap(), "programs:sizes").is_some()
}

/// Measures the real size of program folders (all, or the given keys) and keeps it.
/// Saved after each folder: game libraries can take minutes and the app may close meanwhile.
pub fn measure(st: &State, keys: Option<Vec<String>>) -> R<()> {
    let mut map = sizes(st);
    let save = |m: &HashMap<String, u64>| history::save_scan(&st.db.lock().unwrap(), "programs:sizes", &json!(m)).map_err(|e| e.to_string());
    save(&map)?;
    for p in read_all() {
        if keys.as_ref().is_some_and(|k| !k.contains(&p.key)) {
            continue;
        }
        if let Some(l) = &p.location {
            map.insert(p.key.clone(), tools::dir_stats(Path::new(l)).0);
            save(&map)?;
        }
    }
    Ok(())
}

/// Reads Prefetch with admin rights (UAC) and keeps it.
pub fn read_prefetch(st: &State) -> R<usize> {
    let v = elevated::prefetch()?;
    let n = v.as_array().map(|a| a.len()).unwrap_or(0);
    history::save_scan(&st.db.lock().unwrap(), "prefetch", &v).map_err(|e| e.to_string())?;
    Ok(n)
}

// ---------- uninstall ----------

/// Folders offered as leftovers after an uninstall: only these can go to the Recycle Bin through `trash_leftover`.
static LEFTOVERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn still_installed(p: &Program) -> bool {
    if p.source == "store" {
        return read_store().iter().any(|x| x.key == p.key);
    }
    let Some((tag, sub)) = p.key.split_once(':') else { return false };
    let (hive, flag) = match tag {
        "hklm64" => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        "hklm32" => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        _ => (HKEY_CURRENT_USER, 0),
    };
    RegKey::predef(hive).open_subkey_with_flags(format!("{UNINSTALL}\\{sub}"), KEY_READ | flag).is_ok()
}

/// What to start: (program, arguments). Interactive by default; quiet when asked and the vendor offers it.
fn command(p: &Program, quiet: bool) -> R<(String, String)> {
    if let Some(code) = &p.msi {
        if !is_guid(code) {
            return Err("invalid MSI product code".into());
        }
        let sys = format!("{}\\System32\\msiexec.exe", env("windir"));
        return Ok((sys, if quiet { format!("/x {code} /qb- /norestart") } else { format!("/x {code}") }));
    }
    let line = match (&p.quiet, quiet) {
        (Some(q), true) => q,
        _ => p.uninstall.as_ref().ok_or("no uninstaller")?,
    };
    split_cmd(line).ok_or_else(|| "empty uninstall command".into())
}

/// AppData folders named after the program (or publisher\program), plus its own folder if it is still there.
fn leftovers(p: &Program) -> Vec<Value> {
    let clean = clean_name(&p.name).to_lowercase();
    let publisher = clean_name(&p.publisher).to_lowercase();
    let mut found: Vec<PathBuf> = Vec::new();
    if let Some(l) = &p.location {
        let lp = PathBuf::from(l);
        if lp.is_dir() && !shared_folder(&lp) {
            found.push(lp);
        }
    }
    if clean.len() >= 3 {
        for base in [env("APPDATA"), env("LOCALAPPDATA")] {
            for e in std::fs::read_dir(&base).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n == clean {
                    found.push(e.path());
                } else if !publisher.is_empty() && n == publisher {
                    let inner = e.path().join(clean_name(&p.name));
                    if inner.is_dir() {
                        found.push(inner);
                    }
                }
            }
        }
    }
    found.sort();
    found.dedup();
    let mut offered = LEFTOVERS.lock().unwrap();
    found
        .into_iter()
        .filter(|f| f.is_dir() && !shared_folder(f))
        .map(|f| {
            offered.push(f.display().to_string().to_lowercase());
            json!({ "path": f, "size": tools::dir_stats(&f).0 })
        })
        .collect()
}

/// Uninstalls one program after the user confirmed in the window. Checks again that it may be removed.
pub fn uninstall(st: &State, key: &str) -> R<Value> {
    let cfg = st.settings.read().unwrap().programs.clone();
    let all = compute(st);
    let item = all["items"].as_array().into_iter().flatten().find(|v| v["key"] == key).cloned().ok_or("program not found")?;
    if item["blocked"] == true {
        return Err("blocked: critical component (Settings › Programs to allow it)".into());
    }
    let p = read_all().into_iter().find(|p| p.key == key).ok_or("program not found")?;
    let had_folder = p.location.as_ref().is_some_and(|l| Path::new(l).is_dir());
    // the installer's estimate is often missing: measure the folder now to report a real gain
    let before = match (item["size_measured"].as_bool(), &p.location) {
        (Some(false), Some(l)) if had_folder => tools::dir_stats(Path::new(l)).0,
        _ => item["size"].as_u64().unwrap_or(0),
    };

    let mut exit_code: Option<u32> = None;
    if p.source == "store" {
        use windows::core::HSTRING;
        let pm = windows::Management::Deployment::PackageManager::new().map_err(|e| e.to_string())?;
        let full = key.trim_start_matches("store:");
        let r = pm.RemovePackageAsync(&HSTRING::from(full)).map_err(|e| e.to_string())?.get().map_err(|e| e.message().to_string())?;
        let err = r.ErrorText().map(|s| s.to_string()).unwrap_or_default();
        if !err.is_empty() && still_installed(&p) {
            return Err(err);
        }
    } else {
        let (exe, args) = command(&p, cfg.quiet)?;
        let code = elevated::shell_exec(&exe, &args, p.scope == "machine", true)?;
        // some uninstallers copy themselves to %TEMP% and return at once (code 0) and finish later:
        // wait for them; after a failure code (cancelled, error) a short grace period is enough
        let wait = if code == 0 { 180 } else { 10 };
        for _ in 0..wait {
            if !still_installed(&p) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        exit_code = Some(code);
    }
    let removed = !still_installed(&p);
    crate::applog::write(if removed { "INFO" } else { "WARN" }, "uninstall", &format!("{} ({key}): removed={removed} exit_code={exit_code:?}", p.name));
    let gain = if !removed {
        0
    } else if had_folder {
        let left = p.location.as_ref().filter(|l| Path::new(l).is_dir()).map(|l| tools::dir_stats(Path::new(l)).0).unwrap_or(0);
        before.saturating_sub(left)
    } else {
        before
    };
    if removed {
        let _ = history::add_cleanup(&st.db.lock().unwrap(), "program", &p.name, gain, "app");
    }
    let left = if removed && cfg.leftovers { leftovers(&p) } else { vec![] };
    st.wake();
    Ok(json!({ "removed": removed, "gain": gain, "leftovers": left, "code": exit_code }))
}

/// Sends a leftover folder offered after an uninstall to the Recycle Bin.
pub fn trash_leftover(path: &str) -> R<()> {
    let low = path.to_lowercase();
    let mut offered = LEFTOVERS.lock().unwrap();
    if !offered.contains(&low) {
        return Err("refused: not a leftover DevRes offered".into());
    }
    let p = Path::new(path);
    if !p.is_absolute() || !p.is_dir() || shared_folder(p) {
        return Err("refused: protected or missing path".into());
    }
    if let Err(e) = trash::delete(p) {
        // Program Files & co: the Recycle Bin is refused without admin rights. Delete for good, elevated (one UAC).
        applog::write("WARN", "leftover", &format!("{path}: trash refused ({e}); retrying elevated"));
        if path.chars().any(|c| matches!(c, '\'' | '"' | '$' | '`' | '%' | '\n')) {
            return Err(e.to_string());
        }
        let cmd = format!("-NoProfile -WindowStyle Hidden -Command \"Remove-Item -LiteralPath '{path}' -Recurse -Force -ErrorAction SilentlyContinue\"");
        elevated::shell_exec("powershell.exe", &cmd, true, false)?;
        if p.exists() {
            applog::write("ERROR", "leftover", &format!("{path}: still there after elevated delete"));
            return Err(format!("{path}: {e}"));
        }
    }
    applog::write("INFO", "leftover", &format!("{path}: removed"));
    offered.retain(|x| *x != low);
    Ok(())
}

// ---------- winget ----------

/// Rows of `winget upgrade`: the table after the dashes line, cut at the header's column starts.
pub fn parse_winget(out: &str) -> Vec<Value> {
    let lines: Vec<&str> = out.lines().map(|l| l.rsplit('\r').next().unwrap_or(l)).collect();
    let Some(dash) = lines.iter().position(|l| l.trim().len() > 10 && l.trim().chars().all(|c| c == '-')) else { return vec![] };
    if dash == 0 {
        return vec![];
    }
    let header: Vec<char> = lines[dash - 1].chars().collect();
    let cols: Vec<usize> = (0..header.len()).filter(|&i| header[i] != ' ' && (i == 0 || header[i - 1] == ' ')).collect();
    if cols.len() < 4 {
        return vec![];
    }
    let mut out = Vec::new();
    for l in &lines[dash + 1..] {
        let c: Vec<char> = l.chars().collect();
        if c.len() < cols[3] {
            break; // summary line ("3 upgrades available.")
        }
        let field = |k: usize| {
            let a = cols[k].min(c.len());
            let b = cols.get(k + 1).copied().unwrap_or(c.len()).min(c.len());
            c[a..b].iter().collect::<String>().trim().to_string()
        };
        let (name, id, version, available) = (field(0), field(1), field(2), field(3));
        if id.is_empty() || id.contains(' ') || available.is_empty() {
            continue;
        }
        out.push(json!({ "name": name, "id": id, "version": version, "available": available }));
    }
    out
}

/// winget exit code "no applicable upgrade": listed as outdated, but it cannot install it here
/// (installer type, scope or architecture; many launchers update themselves).
const WINGET_NOT_APPLICABLE: i32 = -1978335189;

fn skip_key(u: &Value) -> String {
    format!("{}@{}", u["id"].as_str().unwrap_or(""), u["available"].as_str().unwrap_or(""))
}

pub fn winget_check(st: &State) -> R<Vec<Value>> {
    let o = util::cmd("winget").args(["upgrade", "--accept-source-agreements", "--disable-interactivity"]).output().map_err(|_| "winget introuvable".to_string())?;
    let mut list = parse_winget(&util::decode(&o.stdout));
    // shortcut: a skipped id@version stays hidden until winget lists a newer version of it
    let skipped = history::get_scan(&st.db.lock().unwrap(), "winget_skip").map(|(_, v)| v).unwrap_or_default();
    list.retain(|u| !skipped.as_array().into_iter().flatten().any(|k| k.as_str() == Some(&skip_key(u))));
    history::save_scan(&st.db.lock().unwrap(), "winget", &json!(list)).map_err(|e| e.to_string())?;
    Ok(list)
}

/// Last meaningful lines of winget's output: its progress bars (carriage returns, block characters) are dropped.
fn winget_tail(out: &str) -> String {
    let lines: Vec<&str> = out
        .split(['\n', '\r'])
        .map(str::trim)
        .filter(|l| l.len() > 3 && !l.chars().any(|c| matches!(c, '█' | '▒')) && !l.chars().all(|c| matches!(c, '-' | '\\' | '|' | '/')))
        .collect();
    lines[lines.len().saturating_sub(6)..].join("\n")
}

/// Upgrades one package from the last check (ids are never taken from elsewhere).
/// The result is judged on the new `winget upgrade` list, not on winget's exit code
/// (it is non-zero when a restart is pending, and 0 when the package could not be replaced).
pub fn winget_upgrade(st: &State, id: &str) -> R<String> {
    let known = history::get_scan(&st.db.lock().unwrap(), "winget").map(|(_, v)| v).unwrap_or_default();
    if !known.as_array().into_iter().flatten().any(|x| x["id"] == id) {
        return Err("unknown package: check for updates again".into());
    }
    let o = util::cmd("winget")
        .args(["upgrade", "--id", id, "--exact", "--silent", "--accept-package-agreements", "--accept-source-agreements", "--disable-interactivity"])
        .output()
        .map_err(|_| "winget introuvable".to_string())?;
    let out = util::decode(&o.stdout) + &util::decode(&o.stderr);
    let code = o.status.code();
    applog::write("INFO", "winget", &format!("upgrade {id}: exit {code:?}\n{}", winget_tail(&out)));
    if code == Some(WINGET_NOT_APPLICABLE) {
        let u = known.as_array().into_iter().flatten().find(|x| x["id"] == id).cloned().unwrap_or_default();
        let mut skipped = history::get_scan(&st.db.lock().unwrap(), "winget_skip").map(|(_, v)| v).unwrap_or_default().as_array().cloned().unwrap_or_default();
        skipped.push(json!(skip_key(&u)));
        history::save_scan(&st.db.lock().unwrap(), "winget_skip", &json!(skipped)).map_err(|e| e.to_string())?;
        winget_check(st)?;
        st.wake();
        applog::write("WARN", "winget", &format!("{id}: not applicable, hidden until a newer version"));
        return Err(format!("winget ne peut pas appliquer cette mise à jour sur ce PC ({id}). Le programme se met sans doute à jour lui-même : ouvrez-le. Elle est masquée de la liste jusqu'à une version plus récente."));
    }
    let list = winget_check(st)?;
    st.wake();
    if list.iter().any(|x| x["id"] == id) {
        let why = winget_tail(&out);
        let why = if why.is_empty() { format!("exit code {code:?}") } else { why };
        applog::write("WARN", "winget", &format!("{id} is still listed after upgrade"));
        return Err(format!("{id} is still outdated after winget ran (the app may be open, or the installer needs administrator rights or a restart).\n{why}"));
    }
    Ok(winget_tail(&out))
}

/// Scheduled winget check (collector maintenance tick).
pub fn winget_due(st: &State) -> bool {
    let p = st.settings.read().unwrap().programs.clone();
    let every = match p.winget_every.as_str() {
        "auto" => 6 * 3600,
        "daily" => DAY,
        "weekly" => 7 * DAY,
        _ => return false,
    };
    p.winget && history::get_scan(&st.db.lock().unwrap(), "winget").is_none_or(|(ts, _)| history::now() - ts >= every)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_command_lines() {
        assert_eq!(split_cmd("\"C:\\Program Files\\A\\unins000.exe\" /SILENT"), Some(("C:\\Program Files\\A\\unins000.exe".into(), "/SILENT".into())));
        assert_eq!(split_cmd("C:\\Program Files\\B\\uninst.exe /S"), Some(("C:\\Program Files\\B\\uninst.exe".into(), "/S".into())));
        assert_eq!(exe_of("C:\\x\\app.exe,0"), Some("C:\\x\\app.exe".into()));
        assert_eq!(split_cmd("  "), None);
    }

    #[test]
    fn cleans_names_and_rot13() {
        assert_eq!(clean_name("Microsoft Visual Studio Code (User)"), "Microsoft Visual Studio Code");
        assert_eq!(clean_name("Python 3.12.1 (64-bit)"), "Python");
        assert_eq!(clean_name("7-Zip 24.08 (x64)"), "7-Zip");
        assert_eq!(rot13("Pbqr.rkr"), "Code.exe");
        assert!(is_guid("{23170F69-40C1-2702-2408-000001000000}"));
        assert!(!is_guid("{23170F69-40C1-2702-2408-000001000000}\" & calc"));
    }

    #[test]
    fn knows_dotnet_runtimes() {
        assert_eq!(version_in("microsoft .net runtime - 8.0.11 (x64)"), Some((8, 0)));
        assert_eq!(dotnet_provides("Microsoft Windows Desktop Runtime - 8.0.11 (x64)")[0], ("microsoft.windowsdesktop.app", 8, 0));
        assert_eq!(dotnet_provides("Microsoft ASP.NET Core 9.0.1 - Shared Framework (x64)"), vec![("microsoft.aspnetcore.app", 9, 0)]);
        assert_eq!(dotnet_provides("Microsoft .NET SDK 8.0.404 (x64)").len(), 3);
        assert!(dotnet_provides("Microsoft Visual C++ 2015-2022 Redistributable (x64) - 14.40.33810").is_empty());
    }

    #[test]
    fn future_dates_are_dropped() {
        assert_eq!(not_future(history::now() + 3 * 365 * DAY), None);
        assert!(not_future(history::now() - DAY).is_some());
    }

    #[test]
    fn winget_tail_drops_progress_noise() {
        let out = "  - \r  \\ \r██████▒▒▒▒  40%\rFound Git [Git.Git]\nSuccessfully installed\n";
        assert_eq!(winget_tail(out), "Found Git [Git.Git]\nSuccessfully installed");
    }

    #[test]
    fn parses_winget_tables() {
        let out = "   - \r   \\ \r\nName               Id                    Version   Available Source\n------------------------------------------------------------------\nGit                Git.Git               2.45.0    2.47.1    winget\nVisual Studio Code Microsoft.VisualStud… 1.94.0    1.95.3    winget\n2 upgrades available.\n";
        let v = parse_winget(out);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0]["id"], "Git.Git");
        assert_eq!(v[0]["available"], "2.47.1");
        assert_eq!(v[1]["name"], "Visual Studio Code");
        let fr = "Nom   ID        Version Disponible Source\n----------------------------------------\nGit   Git.Git   2.45.0  2.47.1     winget\n1 mise à niveau disponible.\n";
        assert_eq!(parse_winget(fr)[0]["version"], "2.45.0");
        assert!(parse_winget("Aucune mise à jour disponible.").is_empty());
    }

    #[test]
    fn shared_folders_are_not_a_program_location() {
        assert!(shared_folder(Path::new("C:\\")));
        assert!(shared_folder(Path::new(&env("ProgramW6432"))));
        assert!(!shared_folder(&Path::new(&env("ProgramW6432")).join("7-Zip")));
    }

    #[test]
    fn reads_installed_programs() {
        // this machine has at least one program; every key is unique
        let v = read_all();
        assert!(!v.is_empty());
        let keys: HashSet<&str> = v.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys.len(), v.len());
    }
}

/// Logo + colour of each program; icon source falls back to the first .exe of its folder.
pub fn icons() -> HashMap<String, crate::icons::Icon> {
    let src = read_all()
        .into_iter()
        .filter_map(|p| {
            let fallback = || {
                let loc = Path::new(p.location.as_deref()?);
                let names = exe_names(loc);
                let n = names.iter().find(|n| loc.join(n).is_file())?;
                Some(loc.join(n).display().to_string())
            };
            let s = p.icon.clone().filter(|i| !i.to_lowercase().contains("msiexec")).or_else(fallback)?;
            Some((p.key, s))
        })
        .collect();
    crate::icons::icons(src)
}
