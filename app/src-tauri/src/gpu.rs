//! Graphics cards: load, memory and programs (PDH, like the Task Manager), temperature (driver, through D3DKMT),
//! power and clock (NVML, installed with NVIDIA drivers). Nothing needs admin rights.

use crate::winsys::Pdh;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::Win32::Foundation::LUID;

#[derive(Clone, Default)]
struct Adapter {
    luid: LUID,
    name: String,
    dedicated: u64,
    shared: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Gpu {
    pub name: String,
    /// no memory of its own: `used` and `total` are the PC's RAM it borrows
    pub integrated: bool,
    /// % of its busiest engine, as in the Task Manager
    pub util: f64,
    pub used: u64,
    pub total: u64,
    /// °C
    pub temp: Option<f64>,
    pub fan: Option<u32>,
    /// W
    pub power: Option<f64>,
    /// MHz
    pub clock: Option<u32>,
    /// % by kind of engine: 3D, Copy, VideoDecode…
    pub engines: BTreeMap<String, f64>,
    /// name, % of its busiest engine, bytes, that engine
    pub procs: Vec<(String, f64, u64, String)>,
}

type Values = Vec<(String, f64)>;
/// PDH counters, one value per "pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D".
pub struct Counters {
    pub engines: Values,
    pub dedicated: Values,
    pub shared: Values,
    pub proc_dedicated: Values,
    pub proc_shared: Values,
    pub names: HashMap<u32, String>,
}

fn pid(s: &str) -> Option<u32> {
    s.strip_prefix("pid_")?.split('_').next()?.parse().ok()
}
/// "0x00000000_0x00016db5"
fn luid(s: &str) -> Option<String> {
    let at = s.find("luid_")? + 5;
    s.get(at..at + 21).map(str::to_lowercase)
}
fn key(l: LUID) -> String {
    format!("{:#010x}_{:#010x}", l.HighPart, l.LowPart)
}

/// None the first time: a load needs two readings, the first one would say 0 %.
pub fn read(pdh: &Pdh, visible: bool) -> Option<Vec<Gpu>> {
    let c = pdh.gpu();
    static READ_ONCE: AtomicBool = AtomicBool::new(false);
    if !READ_ONCE.swap(true, Ordering::Relaxed) {
        return None;
    }
    static CARDS: Mutex<(Vec<String>, Vec<Adapter>)> = Mutex::new((Vec::new(), Vec::new()));
    let mut cards = CARDS.lock().unwrap();
    let mut seen: Vec<String> = c.dedicated.iter().filter_map(|x| luid(&x.0)).collect();
    seen.sort();
    if seen != cards.0 {
        *cards = (seen, adapters()); // first reading, driver restarted, external card
    }
    let mut out: Vec<Gpu> = cards.1.iter().map(|a| build(a, &c)).collect();
    let mut twins: HashMap<String, usize> = HashMap::new();
    let mut nvidia = false;
    for (g, a) in out.iter_mut().zip(&cards.1) {
        let n = twins.entry(g.name.clone()).or_default();
        // asking its temperature would wake up a laptop card that Windows switched off
        if g.used > 0 || g.util > 0.0 {
            (g.temp, g.fan) = sensors(a.luid);
            if visible && g.name.contains("NVIDIA") {
                nvidia = true;
                (g.power, g.clock) = nvml(&g.name, *n);
            }
        }
        *n += 1;
        if *n > 1 {
            g.name = format!("{} ({n})", g.name);
        }
    }
    if !nvidia {
        nvml_close();
    }
    Some(out)
}

fn build(a: &Adapter, c: &Counters) -> Gpu {
    let id = key(a.luid);
    let mine = |v: &Values| -> Vec<(Option<u32>, f64)> { v.iter().filter(|x| luid(&x.0).as_deref() == Some(&id)).map(|x| (pid(&x.0), x.1)).collect() };
    let integrated = a.dedicated < 1 << 30;
    let name = |p: Option<u32>| p.and_then(|p| c.names.get(&p)).map(|n| if n.to_lowercase().starts_with("vmmem") { "WSL".into() } else { n.clone() });
    let mut g = Gpu { name: a.name.clone(), integrated, total: if integrated { a.shared } else { a.dedicated }, ..Default::default() };

    let mut engines: HashMap<&str, (String, f64)> = HashMap::new();
    let mut by_proc: HashMap<(String, &str), f64> = HashMap::new();
    for (s, v) in c.engines.iter().filter(|x| luid(&x.0).as_deref() == Some(&id)) {
        let Some((n, kind)) = s.split_once("_eng_").and_then(|(_, r)| r.split_once("_engtype_")) else { continue };
        let kind = kind.rsplit_once('_').filter(|(_, n)| n.parse::<u32>().is_ok()).map_or(kind, |(k, _)| k);
        engines.entry(n).or_insert((kind.to_string(), 0.0)).1 += v;
        if let (true, Some(p)) = (*v > 0.0, name(pid(s))) {
            *by_proc.entry((p, n)).or_default() += v;
        }
    }
    for (kind, v) in engines.values() {
        let v = v.min(100.0);
        g.util = g.util.max(v);
        let e = g.engines.entry(kind.clone()).or_default();
        *e = e.max(v);
    }
    g.engines.remove("");

    let sum = |v: &Values| mine(v).iter().map(|x| x.1 as u64).sum::<u64>();
    g.used = sum(&c.dedicated) + if integrated { sum(&c.shared) } else { 0 };
    let mut procs: HashMap<String, (f64, u64, String)> = HashMap::new();
    for ((p, n), v) in by_proc {
        let e = procs.entry(p).or_default();
        if v > e.0 {
            (e.0, e.2) = (v.min(100.0), engines[n].0.clone());
        }
    }
    let extra = if integrated { mine(&c.proc_shared) } else { vec![] };
    for (p, v) in mine(&c.proc_dedicated).into_iter().chain(extra) {
        if let Some(p) = name(p) {
            procs.entry(p).or_default().1 += v as u64;
        }
    }
    // the desktop draws the windows of the others and Windows counts them there too: keep what they leave
    let others: u64 = procs.iter().filter(|(n, _)| !n.eq_ignore_ascii_case("dwm")).map(|(_, p)| p.1).sum();
    if let Some((_, d)) = procs.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case("dwm")) {
        d.1 = d.1.min(g.used.saturating_sub(others));
    }
    g.procs = procs.into_iter().filter(|(_, p)| p.0 >= 0.05 || p.1 >= 1 << 20).map(|(n, p)| (n, p.0, p.1, p.2)).collect();
    g.procs.sort_by(|a, b| b.1.total_cmp(&a.1).then(b.2.cmp(&a.2)));
    g
}

/// What the history keeps: every program the chart can name (chart_pct starts at 1 %), and the biggest ones.
pub fn compact(gpus: &[Gpu]) -> Vec<Gpu> {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    gpus.iter().cloned().map(|mut g| {
        let mut by_mem: Vec<u64> = g.procs.iter().map(|p| p.2).collect();
        by_mem.sort_by_key(|m| std::cmp::Reverse(*m));
        let big = by_mem.get(7).copied().unwrap_or(0).max(g.total / 100);
        g.procs.retain(|p| p.1 >= 0.5 || p.2 >= big);
        g.procs.iter_mut().for_each(|p| p.1 = round(p.1));
        g.engines.retain(|_, v| *v >= 0.1);
        g.engines.values_mut().for_each(|v| *v = round(*v));
        g.util = round(g.util);
        g
    }).collect()
}

fn adapters() -> Vec<Adapter> {
    use windows::Win32::Graphics::Dxgi::*;
    let mut out = Vec::new();
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return out };
        for i in 0.. {
            let Ok(d) = f.EnumAdapters1(i).and_then(|a| a.GetDesc1()) else { break };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
                let n = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
                out.push(Adapter { luid: d.AdapterLuid, name: String::from_utf16_lossy(&d.Description[..n]).trim().into(), dedicated: d.DedicatedVideoMemory as u64, shared: d.SharedSystemMemory as u64 });
            }
        }
    }
    out
}

/// °C and fan speed, 0 meaning the driver does not say.
fn sensors(luid: LUID) -> (Option<f64>, Option<u32>) {
    use windows::Wdk::Graphics::Direct3D::*;
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, ..Default::default() };
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return (None, None);
        }
        let mut d = D3DKMT_ADAPTER_PERFDATA::default();
        let mut q = D3DKMT_QUERYADAPTERINFO { hAdapter: open.hAdapter, Type: KMTQAITYPE_ADAPTERPERFDATA, pPrivateDriverData: &mut d as *mut _ as _, PrivateDriverDataSize: std::mem::size_of_val(&d) as u32 };
        let ok = D3DKMTQueryAdapterInfo(&mut q).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        (Some(d.Temperature as f64 / 10.0).filter(|t| ok && (1.0..130.0).contains(t)), Some(d.FanRPM).filter(|f| ok && *f > 0))
    }
}

type Dev = *mut std::ffi::c_void;
struct Nvml {
    init: unsafe extern "C" fn() -> i32,
    shutdown: unsafe extern "C" fn() -> i32,
    count: unsafe extern "C" fn(*mut u32) -> i32,
    handle: unsafe extern "C" fn(u32, *mut Dev) -> i32,
    name: unsafe extern "C" fn(Dev, *mut u8, u32) -> i32,
    power: unsafe extern "C" fn(Dev, *mut u32) -> i32,
    clock: unsafe extern "C" fn(Dev, u32, *mut u32) -> i32,
}
static NVML_ON: Mutex<bool> = Mutex::new(false);

fn library() -> Option<&'static Nvml> {
    static LIB: std::sync::OnceLock<Option<Nvml>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| unsafe {
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::*;
        let h = LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        macro_rules! f {
            ($n:literal) => {
                std::mem::transmute(GetProcAddress(h, s!($n))?)
            };
        }
        Some(Nvml { init: f!("nvmlInit_v2"), shutdown: f!("nvmlShutdown"), count: f!("nvmlDeviceGetCount_v2"), handle: f!("nvmlDeviceGetHandleByIndex_v2"), name: f!("nvmlDeviceGetName"), power: f!("nvmlDeviceGetPowerUsage"), clock: f!("nvmlDeviceGetClockInfo") })
    })
    .as_ref()
}

/// W and MHz of the `nth` card with this name.
fn nvml(name: &str, nth: usize) -> (Option<f64>, Option<u32>) {
    let Some(l) = library() else { return (None, None) };
    let mut on = NVML_ON.lock().unwrap();
    unsafe {
        if !*on && (l.init)() != 0 {
            return (None, None);
        }
        *on = true;
        let mut n = 0;
        (l.count)(&mut n);
        let dev = (0..n).filter_map(|i| {
            let (mut d, mut b) = (std::ptr::null_mut(), [0u8; 96]);
            ((l.handle)(i, &mut d) == 0 && (l.name)(d, b.as_mut_ptr(), 96) == 0).then_some(())?;
            let own = std::ffi::CStr::from_bytes_until_nul(&b).ok()?.to_string_lossy().into_owned();
            name.contains(own.trim_start_matches("NVIDIA ")).then_some(d)
        }).nth(nth);
        let Some(d) = dev else { return (None, None) };
        let (mut mw, mut mhz) = (0, 0);
        ((((l.power)(d, &mut mw) == 0).then_some(mw as f64 / 1000.0)), ((l.clock)(d, 0, &mut mhz) == 0).then_some(mhz))
    }
}

/// An open session can keep a laptop card from switching off.
fn nvml_close() {
    let mut on = NVML_ON.lock().unwrap();
    if let (true, Some(l)) = (*on, library()) {
        unsafe { (l.shutdown)() };
        *on = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_engines_add_up() {
        let l = "luid_0x00000000_0x00016DB5_phys_0";
        let v = |x: &[(&str, f64)]| -> Values { x.iter().map(|(s, v)| (s.replace("L", l), *v)).collect() };
        let mb = 1048576.0;
        let c = Counters {
            engines: v(&[("pid_1_L_eng_0_engtype_3D", 30.0), ("pid_2_L_eng_0_engtype_3D", 20.0), ("pid_3_L_eng_0_engtype_3D", 5.0), ("pid_1_L_eng_4_engtype_Copy", 40.0), ("pid_3_L_eng_9_engtype_Compute_1", 7.0),
                ("pid_1_luid_0x00000000_0x00000001_phys_0_eng_0_engtype_3D", 99.0)]),
            dedicated: v(&[("L", 1000.0 * mb)]),
            shared: v(&[("L", 50.0 * mb)]),
            proc_dedicated: v(&[("pid_1_L", 300.0 * mb), ("pid_2_L", 200.0 * mb), ("pid_4_L", 2700.0 * mb)]),
            proc_shared: vec![],
            names: [(1, "game"), (2, "game"), (3, "vmmemWSL"), (4, "dwm")].map(|(p, n)| (p, n.to_string())).into(),
        };
        let a = Adapter { luid: LUID { LowPart: 0x16DB5, HighPart: 0 }, name: "Card".into(), dedicated: 6 << 30, shared: 8 << 30 };
        let g = build(&a, &c);
        assert_eq!((g.util, g.used, g.integrated), (55.0, 1000 << 20, false));
        assert_eq!(g.engines, BTreeMap::from([("3D".into(), 55.0), ("Copy".into(), 40.0), ("Compute".into(), 7.0)]));
        assert_eq!(g.procs, [("game".into(), 50.0, 500 << 20, "3D".into()), ("WSL".into(), 7.0, 0, "Compute".into()), ("dwm".into(), 0.0, 500 << 20, "".into())]);
        let i = build(&Adapter { dedicated: 128 << 20, ..a }, &c);
        assert_eq!((i.used, i.total), (1050 << 20, 8 << 30)); // borrows the RAM
    }

    #[test]
    fn reads_this_pc() {
        let p = Pdh::new().unwrap();
        assert!(read(&p, true).is_none());
        std::thread::sleep(std::time::Duration::from_millis(1100));
        crate::winsys::memory(Some(&p));
        let t = std::time::Instant::now();
        for g in read(&p, true).unwrap() {
            println!("{} util {:.1} mem {}/{} temp {:?} fan {:?} power {:?} clock {:?} {:?}\n  {:?}", g.name, g.util, g.used >> 20, g.total >> 20, g.temp, g.fan, g.power, g.clock, g.engines, &g.procs[..g.procs.len().min(8)]);
            assert!(g.util <= 100.0 && g.used <= g.total);
            println!("  history: {} bytes", serde_json::to_string(&compact(&[g])).unwrap().len());
        }
        println!("first {:?}", t.elapsed());
        let t = std::time::Instant::now();
        crate::winsys::memory(Some(&p));
        println!("collect {:?}", t.elapsed());
        read(&p, true);
        println!("collect + read {:?}", t.elapsed());
    }
}
