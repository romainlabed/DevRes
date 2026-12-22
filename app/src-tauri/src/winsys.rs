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
    "\\Process(vmmemWSL)\\% Processor Time",
    // the kernel's own memory
    "\\Memory\\Pool Paged Resident Bytes",
    "\\Memory\\Pool Nonpaged Bytes",
    "\\Memory\\System Cache Resident Bytes",
    "\\Memory\\System Driver Resident Bytes",
    "\\Memory\\System Code Resident Bytes",
];

/// PDH_FMT_LARGE | PDH_FMT_NOCAP100 (missing from the windows crate): a process on several cores goes past 100 %.
const NOCAP: PDH_FMT = PDH_FMT(PDH_FMT_LARGE.0 | 0x8000);

/// Counters with one value per instance.
const ARRAYS: [&str; 17] = [
    "\\Process(*)\\% Processor Time",
    "\\Thermal Zone Information(*)\\High Precision Temperature",
    "\\Processor(_Total)\\% Interrupt Time",
    "\\Processor(_Total)\\% DPC Time",
    "\\Process(*)\\Working Set - Private", // shared pages would count once per service
    "\\Process(*)\\ID Process",
    "\\GPU Engine(*)\\Utilization Percentage",
    "\\GPU Adapter Memory(*)\\Dedicated Usage",
    "\\GPU Adapter Memory(*)\\Shared Usage",
    "\\GPU Process Memory(*)\\Dedicated Usage",
    "\\GPU Process Memory(*)\\Shared Usage",
    "\\Process(*)\\Working Set",
    "\\PhysicalDisk(*)\\% Idle Time",
    "\\PhysicalDisk(_Total)\\Disk Read Bytes/sec",
    "\\PhysicalDisk(_Total)\\Disk Write Bytes/sec",
    "\\Network Interface(*)\\Bytes Received/sec",
    "\\Network Interface(*)\\Bytes Sent/sec",
];

pub struct Pdh {
    query: isize,
    counters: Vec<isize>,
    arrays: Vec<isize>,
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
            let add = |c: &&str| {
                let mut h = PDH_HCOUNTER::default();
                let _ = PdhAddEnglishCounterW(q, &HSTRING::from(*c), 0, &mut h);
                h.0 as isize
            };
            let counters = COUNTERS.iter().map(add).collect();
            let arrays = ARRAYS.iter().map(add).collect();
            let _ = PdhCollectQueryData(q);
            Some(Pdh { query: q.0 as isize, counters, arrays })
        }
    }

    fn read(&self) -> Vec<u64> {
        unsafe {
            let _ = PdhCollectQueryData(PDH_HQUERY(self.query as _));
            self.counters
                .iter()
                .map(|h| {
                    let mut v = PDH_FMT_COUNTERVALUE::default();
                    if *h == 0 || PdhGetFormattedCounterValue(PDH_HCOUNTER(*h as _), NOCAP, None, &mut v) != 0 {
                        return 0;
                    }
                    v.Anonymous.largeValue.max(0) as u64
                })
                .collect()
        }
    }

    /// (instance, value) of ARRAYS[i], from the last `read`.
    fn array(&self, i: usize) -> Vec<(String, f64)> {
        let h = PDH_HCOUNTER(self.arrays[i] as _);
        let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000); // see NOCAP
        let (mut size, mut n) = (0u32, 0u32);
        unsafe {
            if self.arrays[i] == 0 || PdhGetFormattedCounterArrayW(h, fmt, &mut size, &mut n, None) != PDH_MORE_DATA {
                return vec![];
            }
            let mut buf = vec![0u64; size as usize / 8 + 1]; // u64: the items need this alignment
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(h, fmt, &mut size, &mut n, Some(items)) != 0 {
                return vec![];
            }
            std::slice::from_raw_parts(items, n as usize)
                .iter()
                .filter(|x| x.FmtValue.CStatus <= 1) // valid data, new data
                .map(|x| (x.szName.to_string().unwrap_or_default(), x.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }

    /// Hottest ACPI thermal zone in °C: the only sensor Windows gives without a driver. None on PCs that have none.
    pub fn temperature(&self) -> Option<f64> {
        self.array(1).into_iter().map(|(_, t)| t / 10.0 - 273.15).filter(|t| (1.0..125.0).contains(t)).reduce(f64::max)
    }

    /// Disks and network now, from the last `read`, in bytes per second.
    pub fn io(&self) -> Io {
        let top = |i| self.array(i).into_iter().map(|x| x.1).fold(0.0, f64::max);
        Io {
            busy: self.array(12).into_iter().filter(|(n, _)| n != "_Total").map(|(_, idle)| (100.0 - idle).clamp(0.0, 100.0)).fold(0.0, f64::max),
            read: top(13),
            write: top(14),
            // shortcut: the busiest adapter only, as a VPN or WSL adapter carries the same traffic again; add them up if two real links are used at once
            down: top(15),
            up: top(16),
        }
    }

    /// Memory of its own of each process: both lists come from the same reading, in the same order.
    pub fn private(&self) -> HashMap<u32, u64> {
        self.array(5).into_iter().zip(self.array(4)).filter(|(a, b)| a.0 == b.0).map(|(a, b)| (a.1 as u32, b.1 as u64)).collect()
    }

    /// Every process by lowercase name, protected ones included, plus the hardware interrupts.
    pub fn processes(&self) -> HashMap<String, Seen> {
        let mut v = by_name(self.array(0), self.array(4), self.array(11), crate::cpu::threads());
        let irq = self.array(2).iter().chain(self.array(3).iter()).map(|x| x.1).sum::<f64>();
        v.insert(INTERRUPTS.to_lowercase(), Seen { name: INTERRUPTS.into(), count: 1, cpu: irq as f32, ..Default::default() });
        v
    }
}

impl Pdh {
    /// Graphics cards, from the last `read`.
    pub fn gpu(&self) -> crate::gpu::Counters {
        crate::gpu::Counters {
            names: self.array(5).into_iter().map(|(n, pid)| (pid as u32, base_name(&n).to_string())).collect(),
            engines: self.array(6),
            dedicated: self.array(7),
            shared: self.array(8),
            proc_dedicated: self.array(9),
            proc_shared: self.array(10),
        }
    }
}

/// "svchost#12" → "svchost"
fn base_name(name: &str) -> &str {
    name.rsplit_once('#').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(name, |(b, _)| b)
}

const INTERRUPTS: &str = "System interrupts";

/// What PDH says of the processes sharing a name.
#[derive(Default)]
pub struct Seen {
    name: String,
    count: u32,
    /// % of the machine
    cpu: f32,
    /// its own memory, as in the Task Manager
    mem: u64,
    /// with the pages other programs use too
    working_set: u64,
}

/// Adds up "svchost", "svchost#1"… PDH counts 100 % per core.
fn by_name(cpu: Vec<(String, f64)>, mem: Vec<(String, f64)>, ws: Vec<(String, f64)>, threads: f64) -> HashMap<String, Seen> {
    let mut m: HashMap<String, Seen> = HashMap::new();
    let all = cpu.into_iter().map(|(n, v)| (n, v, 0.0, 0.0)).chain(mem.into_iter().map(|(n, v)| (n, 0.0, v, 0.0))).chain(ws.into_iter().map(|(n, v)| (n, 0.0, 0.0, v)));
    for (name, cpu, mem, ws) in all {
        let base = base_name(&name);
        let key = base.to_lowercase();
        // vmmem is WSL, counted by its own programs
        if key != "_total" && key != "idle" && !key.starts_with("vmmem") {
            let s = m.entry(key).or_insert_with(|| Seen { name: base.to_string(), ..Default::default() });
            s.cpu += (cpu / threads) as f32;
            s.mem += mem as u64;
            s.working_set += ws as u64;
            s.count += (mem > 0.0) as u32;
        }
    }
    m
}

/// sysinfo cannot read the processes Windows protects (kernel, antivirus, services) and says 0 or skips them: fill them in.
/// It also counts shared pages in every program: take their own memory instead, the total then fits in the RAM.
pub fn fill_protected(groups: &mut Vec<ProcGroup>, mut pdh: HashMap<String, Seen>, private: &HashMap<u32, u64>) {
    for g in groups.iter_mut() {
        if let Some(s) = pdh.remove(&g.name.to_lowercase()) {
            if g.protected || g.cpu == 0.0 {
                g.cpu = g.cpu.max(s.cpu);
            }
            if g.protected {
                g.count = g.count.max(s.count);
            }
            if s.mem > 0 {
                (g.mem, g.shared) = (s.mem, s.working_set.saturating_sub(s.mem));
                for p in &mut g.procs {
                    p.mem = private.get(&p.pid).copied().unwrap_or(p.mem);
                }
                g.procs.sort_by_key(|p| std::cmp::Reverse(p.mem));
            }
        }
    }
    groups.extend(pdh.into_values().filter(|s| s.cpu >= 0.05 || s.mem >= 1 << 20).map(|s| ProcGroup { name: s.name, count: s.count.max(1), mem: s.mem, shared: s.working_set.saturating_sub(s.mem), cpu: s.cpu, cpu_total: 0.0, protected: true, procs: vec![] }));
    groups.sort_by_key(|g| std::cmp::Reverse(g.mem));
}

#[derive(Serialize, Clone, Default)]
pub struct Io {
    /// % of the time the busiest disk works
    pub busy: f64,
    pub read: f64,
    pub write: f64,
    pub down: f64,
    pub up: f64,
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
    /// % of the machine used by the WSL VM: Windows refuses to open that process, only PDH tells
    pub vmmem_cpu: f32,
    /// kernel, drivers and their cache
    pub kernel: u64,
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
        vmmem_cpu: (c[8] as f64 / crate::cpu::threads()) as f32,
        kernel: c[9..14].iter().sum(),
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
    /// pages it uses with other programs, not in `mem`
    pub shared: u64,
    pub cpu: f32,
    /// CPU seconds used by the group's live processes since they started (activity tracking).
    pub cpu_total: f64,
    /// system process DevRes refuses to kill (see PROTECTED)
    pub protected: bool,
    pub procs: Vec<WinProc>,
}

/// CPU time in ms used since the previous reading `prev` (start time, CPU time), `gap` ms ago.
/// sysinfo's own figure stays at 0 for the first two readings of a process: a short peak would never get a name.
fn cpu_since(prev: Option<(u64, u64)>, start: u64, ms: u64, age: u64, gap: u64) -> u64 {
    match prev {
        Some((s, before)) if s == start => ms.saturating_sub(before),
        _ if age <= gap / 1000 + 1 => ms.min(gap * crate::cpu::threads() as u64), // started since
        _ => 0, // DevRes itself just started
    }
}

/// Windows processes grouped by executable name, biggest first, each with its processes.
pub fn process_groups(sys: &mut sysinfo::System) -> Vec<ProcGroup> {
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing().with_memory().with_cpu(),
    );
    type Last = Option<(std::time::Instant, HashMap<u32, (u64, u64)>)>;
    static LAST: std::sync::Mutex<Last> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    let gap = last.as_ref().map_or(0, |(at, _)| at.elapsed().as_millis() as u64);
    let mut seen = HashMap::new();
    let cores = crate::cpu::threads() as f32;
    let mut m: HashMap<String, ProcGroup> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().trim_end_matches(".exe").to_string();
        let (start, ms) = (p.start_time(), p.accumulated_cpu_time());
        let used = last.as_ref().map_or(0, |(_, l)| cpu_since(l.get(&pid.as_u32()).copied(), start, ms, p.run_time(), gap));
        let cpu = used as f32 * 100.0 / gap.max(1) as f32 / cores;
        seen.insert(pid.as_u32(), (start, ms));
        let g = m.entry(name.to_lowercase()).or_insert(ProcGroup { protected: protected_name(&name), name, count: 0, mem: 0, shared: 0, cpu: 0.0, cpu_total: 0.0, procs: vec![] });
        g.count += 1;
        g.mem += p.memory();
        g.cpu += cpu;
        g.cpu_total += p.accumulated_cpu_time() as f64 / 1000.0;
        g.procs.push(WinProc { pid: pid.as_u32(), mem: p.memory(), cpu, secs: p.run_time() });
    }
    *last = Some((std::time::Instant::now(), seen));
    let mut v: Vec<ProcGroup> = m.into_values().filter(|g| g.mem > 0).collect();
    for g in &mut v {
        g.procs.sort_by_key(|p| std::cmp::Reverse(p.mem));
    }
    v.sort_by_key(|g| std::cmp::Reverse(g.mem));
    v
}

/// Load of the whole machine and of each logical core, in %, since the previous call. Null the first time (sysinfo says 100).
pub fn cpu(sys: &mut sysinfo::System) -> serde_json::Value {
    static READ_ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    sys.refresh_cpu_usage();
    if !READ_ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return serde_json::Value::Null;
    }
    static PHYSICAL: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    serde_json::json!({
        "total": sys.global_cpu_usage(), "cores": sys.cpus().iter().map(|c| c.cpu_usage()).collect::<Vec<_>>(),
        "name": sys.cpus().first().map(|c| c.brand().trim()), "physical": PHYSICAL.get_or_init(sysinfo::System::physical_core_count), "uptime": sysinfo::System::uptime(),
    })
}

/// Titled windows on screen with their process (minimized counts, hidden or suspended does not).
fn windows_open() -> Vec<(isize, u32)> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible};
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
        if IsWindowVisible(h).as_bool() && cloaked == 0 && GetWindowTextLengthW(h) > 0 {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            (*(out.0 as *mut Vec<(isize, u32)>)).push((h.0 as isize, pid));
        }
        true.into()
    }
    let mut list: Vec<(isize, u32)> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// Apps running in the background: no window, and not started from an app that has one (a build in a terminal).
/// `sys` must have been refreshed by process_groups. System processes are left out.
pub fn background<'a>(sys: &sysinfo::System, groups: &'a [ProcGroup]) -> Vec<&'a ProcGroup> {
    let windows: std::collections::HashSet<u32> = windows_open().into_iter().map(|w| w.1).collect();
    let shown = |pid: u32| {
        let mut p = sysinfo::Pid::from_u32(pid);
        for _ in 0..32 {
            let Some(x) = sys.process(p) else { return false };
            // everything the user starts descends from the shell: stop there
            if x.name().eq_ignore_ascii_case("explorer.exe") {
                return false;
            }
            if windows.contains(&p.as_u32()) {
                return true;
            }
            match x.parent() {
                Some(q) if q != p => p = q,
                _ => return false,
            }
        }
        false
    };
    groups.iter().filter(|g| !g.protected && !g.procs.iter().any(|p| shown(p.pid))).collect()
}

/// Windows processes never killed from DevRes: the session, the shell, WSL and Docker's VM would go down with them.
const PROTECTED: &[&str] = &[
    "system", "idle", "system idle process", "registry", "secure system", "memory compression", "smss", "csrss", "wininit", "winlogon",
    "services", "lsass", "lsaiso", "svchost", "dwm", "explorer", "fontdrvhost", "sihost", "ctfmon", "taskhostw", "spoolsv", "audiodg",
    "searchhost", "startmenuexperiencehost", "shellexperiencehost", "runtimebroker", "textinputhost", "conhost", "msmpeng", "nissrv",
    "securityhealthservice", "wudfhost", "dllhost", "wmiprvse", "vmmem", "vmmemwsl", "vmcompute", "vmwp", "wslservice", "wslhost",
    "wsl", "wslrelay", "com.docker.backend", "devres", "system interrupts",
];

pub fn protected_name(name: &str) -> bool {
    let n = name.trim_end_matches(".exe").to_lowercase();
    PROTECTED.contains(&n.as_str())
}

/// Processes of the app `name` (grouped like process_groups), or only `pid` in it.
/// Refuses protected names and DevRes's own process tree (its WebView2 children).
fn targets(sys: &mut sysinfo::System, name: &str, pid: Option<u32>) -> Result<Vec<sysinfo::Pid>, String> {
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
        return Err(format!("{name}: part of Atlas, protected"));
    }
    Ok(targets)
}

/// Asks the app to close, like a click on the X of each window, and waits up to 10 s. Never kills.
/// Returns the program's path, to start it again later. Errors: "no_window" (lives in the tray), "still_running".
pub fn close(name: &str) -> Result<Option<String>, String> {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
    let mut sys = sysinfo::System::new();
    let list = targets(&mut sys, name, None)?;
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&list), false, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::Always));
    // the first process of the app, not one of its helpers
    let main = list.iter().filter_map(|p| sys.process(*p)).find(|p| p.parent().is_none_or(|q| !list.contains(&q)));
    let path = main.and_then(|p| p.exe()).map(|e| e.display().to_string());
    let windows: Vec<isize> = windows_open().into_iter().filter(|w| list.contains(&sysinfo::Pid::from_u32(w.1))).map(|w| w.0).collect();
    if windows.is_empty() {
        return Err("no_window".into());
    }
    for w in windows {
        unsafe {
            let _ = PostMessageW(Some(HWND(w as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if targets(&mut sys, name, None).is_err() {
            return Ok(path);
        }
    }
    Err("still_running".into())
}

/// Kills the app `name`, or only `pid` in it (see `targets`). Returns how many processes were killed.
pub fn kill(sys: &mut sysinfo::System, name: &str, pid: Option<u32>) -> Result<u32, String> {
    let targets = targets(sys, name, pid)?;
    let killed = targets.iter().filter(|p| sys.process(**p).is_some_and(|x| x.kill())).count() as u32;
    if killed == 0 {
        return Err(format!("{name}: access denied (process run as administrator or by another user)"));
    }
    Ok(killed)
}

pub struct AppExe {
    /// without .exe
    pub name: String,
    pub exe: Option<String>,
    /// has a window on screen
    pub window: bool,
}

/// Each app running now, once.
pub fn app_exes(sys: &mut sysinfo::System) -> Vec<AppExe> {
    sys.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing().with_exe(sysinfo::UpdateKind::OnlyIfNotSet));
    let windows: std::collections::HashSet<u32> = windows_open().into_iter().map(|w| w.1).collect();
    let mut m: HashMap<String, AppExe> = HashMap::new();
    for (pid, p) in sys.processes() {
        let name = p.name().to_string_lossy().trim_end_matches(".exe").to_string();
        let e = m.entry(name.to_lowercase()).or_insert(AppExe { name, exe: None, window: false });
        e.exe = e.exe.take().or_else(|| p.exe().map(|x| x.display().to_string()).filter(|x| !x.is_empty()));
        e.window |= windows.contains(&pid.as_u32());
    }
    m.into_values().collect()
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
    fn background_leaves_out_system_processes() {
        let mut sys = sysinfo::System::new();
        let groups = super::process_groups(&mut sys);
        let bg = super::background(&sys, &groups);
        assert!(bg.len() < groups.len());
        assert!(bg.iter().all(|g| !g.protected));
    }

    #[test]
    fn new_processes_count_from_their_start() {
        use super::cpu_since;
        assert_eq!(cpu_since(Some((50, 1000)), 50, 1600, 900, 2000), 600);
        assert_eq!(cpu_since(None, 50, 1500, 2, 2000), 1500); // started between two readings
        assert_eq!(cpu_since(Some((9, 8000)), 50, 1500, 2, 2000), 1500); // same pid, another process
        assert_eq!(cpu_since(None, 50, 90_000, 900, 2000), 0); // already there, never read
    }

    #[test]
    fn protected_processes_get_their_cpu() {
        let m = super::by_name(vec![("svchost".into(), 40.0), ("svchost#12".into(), 60.0), ("Idle".into(), 900.0), ("_Total".into(), 1000.0), ("vmmemWSL".into(), 80.0), ("MsMpEng".into(), 100.0), ("app".into(), 200.0)],
            vec![("svchost".into(), 30.0), ("svchost#12".into(), 20.0), ("vmmemWSL".into(), 9e9), ("MsMpEng".into(), 500.0), ("app".into(), 7.0)],
            vec![("svchost".into(), 80.0), ("app".into(), 9.0)], 10.0);
        let g = |name: &str, cpu: f32| super::ProcGroup { protected: super::protected_name(name), name: name.into(), count: 1, mem: 1, shared: 0, cpu, cpu_total: 0.0, procs: vec![] };
        let mut v = vec![g("svchost", 2.0), g("app", 15.0)];
        super::fill_protected(&mut v, m, &Default::default());
        let got: Vec<_> = v.iter().map(|g| (g.name.as_str(), g.cpu, g.mem, g.shared, g.count)).collect();
        assert_eq!(got, [("MsMpEng", 10.0, 500, 0, 1), ("svchost", 10.0, 50, 30, 2), ("app", 15.0, 7, 2, 1)]);
    }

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
