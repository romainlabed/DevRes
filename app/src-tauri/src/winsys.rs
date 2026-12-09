//! Windows side: memory counters (PDH), processes, volumes.

use serde::Serialize;
use std::collections::HashMap;
use windows::core::HSTRING;
use windows::Win32::System::Performance::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const COUNTERS: &[&str] = &[
    "\\Memory\\Standby Cache Core Bytes",
    "\\Memory\\Standby Cache Normal Priority Bytes",
    "\\Memory\\Standby Cache Reserve Bytes",
    "\\Memory\\Modified Page List Bytes",
    "\\Memory\\Committed Bytes",
    "\\Memory\\Commit Limit",
    "\\Process(Memory Compression)\\Working Set",
    "\\Process(vmmemWSL)\\Working Set",
];

pub struct Pdh {
    query: isize,
    counters: Vec<isize>,
}
// PDH handles are plain kernel handles, used behind a Mutex.
unsafe impl Send for Pdh {}

impl Pdh {
    pub fn new() -> Option<Pdh> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            let counters = COUNTERS
                .iter()
                .map(|c| {
                    let mut h = PDH_HCOUNTER::default();
                    let _ = PdhAddEnglishCounterW(q, &HSTRING::from(*c), 0, &mut h);
                    h.0 as isize
                })
                .collect();
            let _ = PdhCollectQueryData(q);
            Some(Pdh { query: q.0 as isize, counters })
        }
    }

    fn read(&self) -> Vec<u64> {
        unsafe {
            let _ = PdhCollectQueryData(PDH_HQUERY(self.query as _));
            self.counters
                .iter()
                .map(|h| {
                    let mut v = PDH_FMT_COUNTERVALUE::default();
                    if *h == 0 || PdhGetFormattedCounterValue(PDH_HCOUNTER(*h as _), PDH_FMT_LARGE, None, &mut v) != 0 {
                        return 0;
                    }
                    v.Anonymous.largeValue.max(0) as u64
                })
                .collect()
        }
    }
}

#[derive(Serialize, Clone, Default)]
pub struct WinMem {
    pub total: u64,
    pub available: u64,
    pub used: u64,
    pub standby: u64,
    pub modified: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub compressed: u64,
    pub vmmem: u64,
}

pub fn memory(pdh: Option<&Pdh>) -> WinMem {
    let mut st = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe {
        let _ = GlobalMemoryStatusEx(&mut st);
    }
    let c = pdh.map(|p| p.read()).unwrap_or_else(|| vec![0; COUNTERS.len()]);
    WinMem {
        total: st.ullTotalPhys,
        available: st.ullAvailPhys,
        used: st.ullTotalPhys - st.ullAvailPhys,
        standby: c[0] + c[1] + c[2],
        modified: c[3],
        committed: c[4],
        commit_limit: c[5],
        compressed: c[6],
        vmmem: c[7],
    }
}

#[derive(Serialize, Clone)]
pub struct WinProc {
    pub pid: u32,
    pub mem: u64,
    /// % of the whole machine (all cores), measured since the previous refresh.
    pub cpu: f32,
    pub secs: u64,
}

#[derive(Serialize, Clone)]
pub struct ProcGroup {
    pub name: String,
    pub count: u32,
    pub mem: u64,
    pub cpu: f32,
    /// CPU seconds used by the group's live processes since they started (activity tracking).
    pub cpu_total: f64,
    /// system process DevRes refuses to kill (see PROTECTED)
    pub protected: bool,
    pub procs: Vec<WinProc>,
}

/// Windows processes grouped by executable name, biggest first, each with its processes.
pub fn process_groups(sys: &mut sysinfo::System) -> Vec<ProcGroup> {
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_memory().with_cpu(),
    );
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f32;
    let mut m: HashMap<String, ProcGroup> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().trim_end_matches(".exe").to_string();
        let cpu = p.cpu_usage() / cores;
        let g = m.entry(name.to_lowercase()).or_insert(ProcGroup { protected: protected_name(&name), name, count: 0, mem: 0, cpu: 0.0, cpu_total: 0.0, procs: vec![] });
        g.count += 1;
        g.mem += p.memory();
        g.cpu += cpu;
        g.cpu_total += p.accumulated_cpu_time() as f64 / 1000.0;
        g.procs.push(WinProc { pid: pid.as_u32(), mem: p.memory(), cpu, secs: p.run_time() });
    }
    let mut v: Vec<ProcGroup> = m.into_values().filter(|g| g.mem > 0).collect();
    for g in &mut v {
        g.procs.sort_by_key(|p| std::cmp::Reverse(p.mem));
    }
    v.sort_by_key(|g| std::cmp::Reverse(g.mem));
    v
}

/// Windows processes never killed from DevRes: the session, the shell, WSL and Docker's VM would go down with them.
const PROTECTED: &[&str] = &[
    "system", "idle", "system idle process", "registry", "secure system", "memory compression", "smss", "csrss", "wininit", "winlogon",
    "services", "lsass", "lsaiso", "svchost", "dwm", "explorer", "fontdrvhost", "sihost", "ctfmon", "taskhostw", "spoolsv", "audiodg",
    "searchhost", "startmenuexperiencehost", "shellexperiencehost", "runtimebroker", "textinputhost", "conhost", "msmpeng", "nissrv",
    "securityhealthservice", "wudfhost", "dllhost", "wmiprvse", "vmmem", "vmmemwsl", "vmcompute", "vmwp", "wslservice", "wslhost",
    "wsl", "wslrelay", "com.docker.backend", "devres",
];

pub fn protected_name(name: &str) -> bool {
    let n = name.trim_end_matches(".exe").to_lowercase();
    PROTECTED.contains(&n.as_str())
}

/// Kills every process of the app `name` (grouped like process_groups), or only `pid` in it.
/// Refuses protected names and DevRes's own process tree (its WebView2 children). Returns how many were killed.
pub fn kill(sys: &mut sysinfo::System, name: &str, pid: Option<u32>) -> Result<u32, String> {
    if protected_name(name) {
        return Err(format!("{name}: system process, protected"));
    }
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing());
    let me = sysinfo::Pid::from_u32(std::process::id());
    let ours = |mut p: sysinfo::Pid| {
        for _ in 0..64 {
            if p == me {
                return true;
            }
            match sys.process(p).and_then(|x| x.parent()) {
                Some(q) if q != p => p = q,
                _ => return false,
            }
        }
        false
    };
    let key = name.trim_end_matches(".exe").to_lowercase();
    let targets: Vec<_> = sys
        .processes()
        .iter()
        .filter(|(p, x)| x.name().to_string_lossy().trim_end_matches(".exe").to_lowercase() == key && pid.is_none_or(|w| p.as_u32() == w))
        .map(|(p, _)| *p)
        .collect();
    if targets.is_empty() {
        return Err(format!("{name}: no such process (already closed?)"));
    }
    if targets.iter().any(|p| ours(*p)) {
        return Err(format!("{name}: part of DevRes, protected"));
    }
    let killed = targets.iter().filter(|p| sys.process(**p).is_some_and(|x| x.kill())).count() as u32;
    if killed == 0 {
        return Err(format!("{name}: access denied (process run as administrator or by another user)"));
    }
    Ok(killed)
}

/// Lowercase paths of the running executables (for the installed programs' last use).
pub fn exe_paths(sys: &mut sysinfo::System) -> Vec<String> {
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet),
    );
    let mut v: Vec<String> = sys.processes().values().filter_map(|p| p.exe()).map(|e| e.display().to_string().to_lowercase()).collect();
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    #[test]
    fn system_processes_are_protected() {
        assert!(super::protected_name("svchost.exe"));
        assert!(super::protected_name("Explorer"));
        assert!(super::protected_name("vmmemWSL"));
        assert!(!super::protected_name("chrome"));
        assert!(super::kill(&mut sysinfo::System::new(), "csrss", None).is_err());
    }
}

#[derive(Serialize, Clone)]
pub struct Volume {
    pub mount: String,
    pub label: String,
    pub fs: String,
    pub kind: String,
    pub removable: bool,
    pub total: u64,
    pub free: u64,
}

pub fn volumes() -> Vec<Volume> {
    let disks = sysinfo::Disks::new_with_refreshed_list();
    let mut v: Vec<Volume> = disks
        .list()
        .iter()
        .map(|d| Volume {
            mount: d.mount_point().display().to_string(),
            label: d.name().to_string_lossy().to_string(),
            fs: d.file_system().to_string_lossy().to_string(),
            kind: format!("{:?}", d.kind()),
            removable: d.is_removable(),
            total: d.total_space(),
            free: d.available_space(),
        })
        .collect();
    v.sort_by(|a, b| a.mount.cmp(&b.mount));
    v
}
