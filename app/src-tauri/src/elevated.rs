//! VHDX compaction with diskpart. Needs admin: the app relaunches itself through UAC
//! with `--elevated-compact <vhdx> <result file>` and waits for it.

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

/// Runs in the normal process: shows UAC, waits, returns diskpart's output.
pub fn compact(vhdx: &str) -> Result<String, String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let result = std::env::temp_dir().join(format!("devres-compact-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&result);
    let params = HSTRING::from(format!("--elevated-compact \"{vhdx}\" \"{}\"", result.display()));
    let verb = HSTRING::from("runas");
    let file = HSTRING::from(exe.as_os_str());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info).map_err(|_| "UAC refusé ou annulé".to_string())?;
        if info.hProcess.is_invalid() {
            return Err("no process".into());
        }
        let ok = WaitForSingleObject(info.hProcess, INFINITE) == WAIT_OBJECT_0;
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        let out = std::fs::read_to_string(&result).unwrap_or_default();
        let _ = std::fs::remove_file(&result);
        if ok && code == 0 { Ok(out) } else { Err(if out.is_empty() { format!("diskpart exit {code}") } else { out }) }
    }
}
