//! wsl.exe, the Lxss registry (VHDX locations) and .wslconfig editing.

use crate::util::{decode, run};
use serde::Serialize;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    pub version: u8,
    pub default: bool,
}

pub fn installed() -> bool {
    crate::util::cmd("wsl.exe").arg("--status").output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn list() -> Vec<Distro> {
    let Ok(o) = crate::util::cmd("wsl.exe").args(["-l", "-v"]).output() else { return vec![] };
    parse_list(&decode(&o.stdout))
}

fn parse_list(text: &str) -> Vec<Distro> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let default = l.trim_start().starts_with('*');
            let f: Vec<&str> = l.trim_start_matches([' ', '*']).split_whitespace().collect();
            if f.len() < 3 {
                return None;
            }
            Some(Distro {
                name: f[0].to_string(),
                running: f[1].eq_ignore_ascii_case("running"),
                version: f[2].parse().unwrap_or(2),
                default,
            })
        })
        .collect()
}

pub fn validate(name: &str) -> Result<(), String> {
    if list().iter().any(|d| d.name == name) { Ok(()) } else { Err(format!("unknown distro '{name}'")) }
}

pub fn terminate(name: &str) -> Result<String, String> {
    validate(name)?;
    run("wsl.exe", &["--terminate", name])
}

pub fn shutdown() -> Result<String, String> {
    run("wsl.exe", &["--shutdown"])
}

pub fn set_sparse(name: &str, on: bool) -> Result<String, String> {
    validate(name)?;
    run("wsl.exe", &["--manage", name, "--set-sparse", if on { "true" } else { "false" }])
}

#[derive(Serialize, Clone)]
pub struct Vhdx {
    /// distro name, or "docker-desktop-data"
    pub owner: String,
    pub path: String,
    /// bytes actually taken on the Windows disk
    pub allocated: u64,
    /// logical file size (max size it has grown to)
    pub logical: u64,
    pub sparse: bool,
}

fn vhdx_info(owner: &str, p: &Path) -> Option<Vhdx> {
    let md = std::fs::metadata(p).ok()?;
    Some(Vhdx {
        owner: owner.into(),
        path: p.display().to_string(),
        allocated: allocated_size(p).unwrap_or(md.len()),
        logical: md.len(),
        sparse: md.file_attributes() & 0x200 != 0,
    })
}

/// Allocated size on disk (differs from len() for sparse or compressed files).
pub fn allocated_size(p: &Path) -> Option<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetCompressedFileSizeW;
    let mut high = 0u32;
    let low = unsafe { GetCompressedFileSizeW(&HSTRING::from(p.as_os_str()), Some(&mut high)) };
    if low == u32::MAX {
        return None;
    }
    Some(((high as u64) << 32) | low as u64)
}

pub fn vhdx_list() -> Vec<Vhdx> {
    let mut out = Vec::new();
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok(lxss) = hkcu.open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss") {
        for k in lxss.enum_keys().flatten() {
            let Ok(d) = lxss.open_subkey(&k) else { continue };
            let name: String = d.get_value("DistributionName").unwrap_or_default();
            let base: String = d.get_value("BasePath").unwrap_or_default();
            let file: String = d.get_value("VhdFileName").unwrap_or_else(|_| "ext4.vhdx".into());
            let base = base.trim_start_matches("\\\\?\\");
            if let Some(v) = vhdx_info(&name, &PathBuf::from(base).join(file)) {
                out.push(v);
            }
        }
    }
    // Docker Desktop keeps its data disk outside the registry
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let disk = PathBuf::from(local).join("Docker\\wsl\\disk");
        for e in std::fs::read_dir(disk).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("vhdx")) {
                if let Some(v) = vhdx_info("docker-desktop-data", &e.path()) {
                    out.push(v);
                }
            }
        }
    }
    out
}

// ---------- .wslconfig ----------

pub fn wslconfig_path() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join(".wslconfig")
}

/// Sets `section.key` to `value` (None removes the key), keeping every other line, comment and order.
pub fn ini_set(text: &str, section: &str, key: &str, value: Option<&str>) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut cur = String::new();
    let mut section_end: Option<usize> = None;
    let mut found: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_lowercase();
            continue;
        }
        if cur == section.to_lowercase() {
            section_end = Some(i);
            if let Some((k, _)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) && !t.starts_with('#') && !t.starts_with(';') {
                    found = Some(i);
                }
            }
        }
    }
    match (found, value) {
        (Some(i), Some(v)) => lines[i] = format!("{key}={v}"),
        (Some(i), None) => {
            lines.remove(i);
        }
        (None, Some(v)) => {
            let header = lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&format!("[{section}]")));
            match (section_end, header) {
                (Some(e), _) => lines.insert(e + 1, format!("{key}={v}")),
                (None, Some(h)) => lines.insert(h + 1, format!("{key}={v}")),
                (None, None) => {
                    if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                        lines.push(String::new());
                    }
                    lines.push(format!("[{section}]"));
                    lines.push(format!("{key}={v}"));
                }
            }
        }
        (None, None) => {}
    }
    let mut s = lines.join("\r\n");
    s.push_str("\r\n");
    s
}

pub fn ini_get(text: &str, section: &str, key: &str) -> Option<String> {
    let mut cur = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with('[') && t.ends_with(']') {
            cur = t[1..t.len() - 1].trim().to_lowercase();
        } else if cur == section.to_lowercase() && !t.starts_with('#') && !t.starts_with(';') {
            if let Some((k, v)) = t.split_once('=') {
                if k.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

/// Applies (section, key, value) changes with a timestamped backup. Returns the backup path.
pub fn wslconfig_apply(changes: &[(String, String, Option<String>)]) -> Result<String, String> {
    let p = wslconfig_path();
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    let mut text = old.clone();
    for (s, k, v) in changes {
        let ok = |x: &str| !x.is_empty() && x.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if !ok(s) || !ok(k) || v.as_deref().is_some_and(|v| v.contains(['\n', '\r'])) {
            return Err(format!("invalid entry {s}.{k}"));
        }
        text = ini_set(&text, s, k, v.as_deref());
    }
    let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let bak = p.with_file_name(format!(".wslconfig.devres-{ts}.bak"));
    if p.exists() {
        std::fs::write(&bak, &old).map_err(|e| e.to_string())?;
    }
    std::fs::write(&p, text).map_err(|e| e.to_string())?;
    Ok(bak.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    const CFG: &str = "[wsl2]\nnetworkingMode=mirrored\ndnsTunneling=true\n\n[experimental]\nhostAddressLoopback=true\n";

    #[test]
    fn ini_keeps_other_keys() {
        let t = ini_set(CFG, "wsl2", "memory", Some("8GB"));
        assert!(t.contains("networkingMode=mirrored") && t.contains("dnsTunneling=true") && t.contains("hostAddressLoopback=true"));
        assert_eq!(ini_get(&t, "wsl2", "memory").as_deref(), Some("8GB"));
        let t = ini_set(&t, "wsl2", "memory", Some("12GB"));
        assert_eq!(t.matches("memory=").count(), 1);
        let t = ini_set(&t, "wsl2", "memory", None);
        assert_eq!(ini_get(&t, "wsl2", "memory"), None);
        let t = ini_set(&t, "experimental", "sparseVhd", Some("true"));
        assert_eq!(ini_get(&t, "experimental", "sparseVhd").as_deref(), Some("true"));
        let t = ini_set("", "wsl2", "swap", Some("4GB"));
        assert_eq!(ini_get(&t, "wsl2", "swap").as_deref(), Some("4GB"));
    }

    #[test]
    fn parses_wsl_list() {
        let d = parse_list("  NAME              STATE           VERSION\n* Ubuntu            Running         2\n  docker-desktop    Stopped         2\n");
        assert_eq!(d.len(), 2);
        assert!(d[0].default && d[0].running && d[0].name == "Ubuntu");
        assert!(!d[1].running && d[1].name == "docker-desktop");
    }
}
