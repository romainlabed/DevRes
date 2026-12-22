//! Apps the user can pick by logo: everything in the Start menu (desktop, Store, games), and what runs now.

use crate::icons::{self, Icon};
use crate::winsys;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING, PWSTR};

#[derive(Serialize, Clone)]
pub struct Installed {
    pub name: String,
    /// its process, lowercase without .exe; None when Windows does not tell (Store apps, tools hosted by another program)
    pub process: Option<String>,
    /// what profiles launch: "shell:AppsFolder\<id>"
    pub path: String,
    /// comes with Windows
    pub system: bool,
    pub icon: Option<Icon>,
}

#[derive(Serialize, Clone)]
pub struct Running {
    pub process: String,
    pub name: String,
    /// has a window on screen
    pub window: bool,
    /// system process, or DevRes: shown, never offered in the picker
    pub protected: bool,
    pub icon: Option<Icon>,
}

/// Prefix of a Start menu app, which Explorer can launch.
pub const SHELL: &str = "shell:AppsFolder\\";

/// Programs that host something else: their name does not identify the app.
const HOSTS: &[&str] = &["cmd", "powershell", "pwsh", "rundll32", "wscript", "cscript", "mshta", "java", "javaw", "wslg", "wsl", "control", "mmc", "update", "applvp", "setup"];

/// Keeps real apps of a Start menu entry (no uninstaller, web page or document): Some((process, comes with Windows)).
fn classify(name: &str, id: &str, target: &str, args: &str) -> Option<(Option<String>, bool)> {
    let (n, t) = (name.to_lowercase(), target.to_lowercase());
    if n.starts_with("uninstall") || n.starts_with("désinstaller") {
        return None;
    }
    if t.is_empty() {
        return id.contains('!').then(|| (None, false)); // Store app
    }
    if t.contains("://") {
        return (!t.starts_with("http")).then_some((None, false)); // steam://rungameid/…
    }
    let stem = t.rsplit('\\').next()?.strip_suffix(".exe")?.to_string();
    if stem.starts_with("unins") || stem == "msiexec" || stem == "explorer" {
        return None;
    }
    let host = HOSTS.contains(&stem.as_str()) || winsys::protected_name(&stem) || (!args.is_empty() && stem.contains("launcher"));
    Some(((!host).then_some(stem), t.contains("\\windows\\")))
}

fn read_start_menu() -> windows::core::Result<Vec<Installed>> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows::Win32::UI::Shell::*;
    const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25), pid: 2 };
    const ARGS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x436F2667_14E2_4FEB_B30A_146C53B5B674), pid: 100 };
    unsafe fn text(p: PWSTR) -> String {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
    let mut out: Vec<Installed> = Vec::new();
    unsafe {
        // own thread (see installed): nothing else uses COM here
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            if items.Next(&mut one, None).is_err() {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (Ok(name), Ok(id)) = (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else { continue };
            let (name, id) = (text(name), text(id));
            let prop = |k: &PROPERTYKEY| windows::core::Interface::cast::<IShellItem2>(&item).and_then(|i| i.GetString(k)).map(|p| text(p)).unwrap_or_default();
            let Some((process, system)) = classify(&name, &id, &prop(&TARGET), &prop(&ARGS)) else { continue };
            if out.iter().any(|a| a.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let icon = windows::core::Interface::cast::<IShellItemImageFactory>(&item)
                .and_then(|f| f.GetImage(windows::Win32::Foundation::SIZE { cx: icons::SIZE, cy: icons::SIZE }, SIIGBF_ICONONLY))
                .ok()
                .and_then(icons::from_bitmap);
            out.push(Installed { name, process, path: format!("{SHELL}{id}"), system, icon });
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    Ok(out)
}

/// Start menu apps, read again after 5 minutes.
pub fn installed() -> Vec<Installed> {
    static CACHE: Mutex<Option<(Instant, Vec<Installed>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((t, v)) = c.as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(300)) {
        let _ = t;
        return v.clone();
    }
    let v = std::thread::spawn(read_start_menu).join().ok().and_then(|r| r.map_err(|e| crate::applog::write("WARN", "apps", &format!("start menu: {e}"))).ok()).unwrap_or_default();
    *c = Some((Instant::now(), v.clone()));
    v
}

/// "Visual Studio Code" for Code.exe: the description its publisher wrote in the file.
fn description(path: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::*;
    let file = HSTRING::from(path);
    unsafe {
        let len = GetFileVersionInfoSizeW(&file, None);
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        GetFileVersionInfoW(&file, None, len, buf.as_mut_ptr() as _).ok()?;
        let query = |key: &str| {
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(buf.as_ptr() as _, &HSTRING::from(key), &mut p, &mut n).as_bool() && n > 0).then_some((p as *const u16, n as usize))
        };
        let (lang, _) = query("\\VarFileInfo\\Translation")?;
        let key = format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", *lang, *lang.add(1));
        let (p, n) = query(&key)?;
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
        let s = s.split('\0').next().unwrap_or("").trim(); // some files announce more than the text
        (!s.is_empty() && s.len() <= 60).then(|| s.to_string())
    }
}

/// Apps running now, with the name and logo people know.
pub fn running(installed: &[Installed]) -> Vec<Running> {
    static NAMES: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);
    let mut sys = sysinfo::System::new();
    let exes = winsys::app_exes(&mut sys);
    let logos = icons::icons(exes.iter().filter_map(|a| Some((a.name.to_lowercase(), a.exe.clone()?))).collect());
    let mut names = NAMES.lock().unwrap();
    let names = names.get_or_insert_with(HashMap::new);
    let mut v: Vec<Running> = exes
        .into_iter()
        .map(|a| {
            let process = a.name.to_lowercase();
            let menu = installed.iter().find(|a| a.process.as_ref() == Some(&process));
            let desc = a.exe.and_then(|e| names.entry(e.clone()).or_insert_with(|| description(&e)).clone());
            Running {
                name: menu.map(|a| a.name.clone()).or(desc).unwrap_or(a.name),
                icon: logos.get(&process).cloned().or_else(|| menu.and_then(|a| a.icon.clone())),
                window: a.window,
                protected: winsys::protected_name(&process),
                process,
            }
        })
        .collect();
    v.sort_by_key(|a| a.name.to_lowercase());
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_menu_entries_are_sorted_out() {
        let c = |n: &str, id: &str, t: &str, a: &str| classify(n, id, t, a);
        assert_eq!(c("Discord", "com.x", "C:\\Users\\r\\Discord\\Discord.exe", ""), Some((Some("discord".into()), false)));
        assert_eq!(c("Magnifier", "x", "C:\\WINDOWS\\system32\\magnify.exe", ""), Some((Some("magnify".into()), true)));
        assert_eq!(c("Spotify", "SpotifyAB.Spotify_x!Spotify", "", ""), Some((None, false)));
        assert_eq!(c("Portal", "x", "steam://rungameid/400", ""), Some((None, false)));
        assert_eq!(c("Git prompt", "x", "C:\\Windows\\System32\\cmd.exe", "/k"), Some((None, true)));
        assert_eq!(c("CurseForge", "x", "C:\\Overwolf\\OverwolfLauncher.exe", "-launchapp x"), Some((None, false)));
        for (n, t) in [("Help", "https://java.com/"), ("Notes", "C:\\a\\NEWS.txt"), ("Désinstaller X", "C:\\x\\a.exe"), ("X", "C:\\x\\unins000.exe"), ("Control Panel", "")] {
            assert_eq!(c(n, "x", t, ""), None, "{n}");
        }
    }

    #[test]
    fn lists_real_apps_with_logos() {
        let i = installed();
        assert!(!i.is_empty() && i.iter().any(|a| a.icon.is_some()));
        assert!(running(&i).iter().any(|r| r.process == "explorer" && r.protected && r.icon.is_some()));
        assert_eq!(description(r"C:\Windows\explorer.exe").as_deref().map(|d| d.contains("Explor")), Some(true));
    }
}
