//! Admin-only work. The app relaunches itself (or a tool) through UAC and waits:
//! VHDX compaction with diskpart, reading C:\Windows\Prefetch, creating a restore point.

use std::path::Path;

/// Runs inside the elevated process.
pub fn run_compact(args: &[String]) -> i32 {
    let (Some(vhdx), Some(result)) = (args.first(), args.get(1)) else { return 2 };
    let write = |s: &str| {
        let _ = std::fs::write(result, s);
    };
    if !vhdx.to_lowercase().ends_with(".vhdx") || vhdx.contains('"') || !Path::new(vhdx).is_file() {
        write("invalid vhdx path");
        return 2;
    }
    let script = std::env::temp_dir().join("devres-compact.txt");
    let body = format!("select vdisk file=\"{vhdx}\"\r\nattach vdisk readonly\r\ncompact vdisk\r\ndetach vdisk\r\nexit\r\n");
    if let Err(e) = std::fs::write(&script, body) {
        write(&e.to_string());
        return 2;
    }
    let out = crate::util::cmd("diskpart.exe").arg("/s").arg(&script).output();
    let _ = std::fs::remove_file(&script);
    match out {
        Ok(o) => {
            write(&crate::util::decode(&o.stdout));
            if o.status.success() { 0 } else { 1 }
        }
        Err(e) => {
            write(&e.to_string());
            2
        }
    }
}

/// Runs inside the elevated process: last run time of each program known to Prefetch, as JSON.
pub fn run_prefetch(args: &[String]) -> i32 {
    let Some(result) = args.first() else { return 2 };
    let dir = Path::new(&std::env::var("windir").unwrap_or_else(|_| "C:\\Windows".into())).join("Prefetch");
    let list: Vec<serde_json::Value> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let stem = name.strip_suffix(".pf")?;
            let exe = stem.rsplit_once('-')?.0.to_lowercase();
            let ts = e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
            Some(serde_json::json!({ "exe": exe, "ts": ts }))
        })
        .collect();
    match std::fs::write(result, serde_json::to_vec(&list).unwrap_or_default()) {
        Ok(_) => 0,
        Err(_) => 2,
    }
}

/// Starts `file params` through ShellExecuteEx and waits for it; `runas` shows UAC. Returns the exit code.
pub fn shell_exec(file: &str, params: &str, runas: bool, show: bool) -> Result<u32, String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

    let params = HSTRING::from(params);
    let verb = HSTRING::from(if runas { "runas" } else { "open" });
    let file = HSTRING::from(file);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: if show { SW_SHOWNORMAL.0 } else { SW_HIDE.0 },
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| if runas { "UAC refusé ou annulé".to_string() } else { "lancement impossible".to_string() })?;
        if info.hProcess.is_invalid() {
            return Ok(0); // handed over to an already running process
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        Ok(code)
    }
}

/// Relaunches DevRes elevated with `flag <args…> <result file>`; returns its exit code and the result file's text.
fn self_elevated(flag: &str, args: &[&str]) -> Result<(u32, String), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let result = std::env::temp_dir().join(format!("devres{flag}-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&result);
    let mut params = flag.to_string();
    for a in args {
        params += &format!(" \"{a}\"");
    }
    params += &format!(" \"{}\"", result.display());
    let code = shell_exec(&exe.display().to_string(), &params, true, false)?;
    let out = std::fs::read_to_string(&result).unwrap_or_default();
    let _ = std::fs::remove_file(&result);
    Ok((code, out))
}

/// Runs in the normal process: shows UAC, waits, returns diskpart's output.
pub fn compact(vhdx: &str) -> Result<String, String> {
    let (code, out) = self_elevated("--elevated-compact", &[vhdx])?;
    if code == 0 { Ok(out) } else { Err(if out.is_empty() { format!("diskpart exit {code}") } else { out }) }
}

/// Prefetch entries [{exe, ts}] read with admin rights.
pub fn prefetch() -> Result<serde_json::Value, String> {
    let (code, out) = self_elevated("--elevated-prefetch", &[])?;
    if code != 0 {
        return Err(format!("prefetch exit {code}"));
    }
    serde_json::from_str(&out).map_err(|e| e.to_string())
}

/// System restore point before a batch uninstall. Windows makes at most one per 24 h and skips the others silently.
pub fn restore_point() -> Result<(), String> {
    let ps = "-NoProfile -NonInteractive -WindowStyle Hidden -Command \"Checkpoint-Computer -Description 'DevRes uninstall' -RestorePointType APPLICATION_UNINSTALL -ErrorAction Stop\"";
    match shell_exec("powershell.exe", ps, true, false)? {
        0 => Ok(()),
        c => Err(format!("Checkpoint-Computer exit {c}")),
    }
}
