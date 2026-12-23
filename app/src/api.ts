import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

// ---------- types (mirror of the Rust JSON) ----------
export type WinMem = { total: number; available: number; used: number; standby: number; modified: number; committed: number; commit_limit: number; compressed: number; vmmem: number; vmmem_cpu: number; kernel: number };
/** App without a window that stays busy: average % of the PC over `secs`. */
export type Hog = { name: string; cpu: number; secs: number; mem: number };
export type WinProc = { pid: number; mem: number; cpu: number; secs: number };
export type ProcGroup = { name: string; count: number; mem: number; shared: number; cpu: number; cpu_total: number; protected: boolean; procs: WinProc[] };
export type Distro = { name: string; running: boolean; version: number; default: boolean };
export type LinuxProc = { pid: number; name: string; cmd: string; rss: number; cpu: number; cpu_pct: number | null };
export type LinuxGroup = { name: string; count: number; rss: number; cpu: number; cpu_pct: number | null; procs: LinuxProc[] };
export type Service = { name: string; mem: number; anon: number; file: number; cpu_usec: number };
export type PerDistro = { name: string; ok: boolean; error?: string; groups: LinuxGroup[]; services: Service[]; df: { total: number; used: number; free: number } | null; docker_sock: boolean; uptime: number };
export type Vm = { total: number; free: number; available: number; cache: number; real: number; slab: number; swap_total: number; swap_used: number };
export type Container = { id: string; name: string; image: string; state: string; status: string; project: string | null; created: number; mem: number; anon: number; file: number; cpu_ns: number; cpu_pct: number | null };
export type DockerDf = {
  layers_size: number;
  images: { id: string; tags: string[] | null; size: number; shared: number; containers: number; created: number }[];
  volumes: { name: string; size: number; refs: number; created: string; project: string | null }[];
  build_cache: { id: string; size: number; in_use: boolean; shared: boolean; last_used: string | null; type: string }[];
  containers: { id: string; size_rw: number | null }[];
};
export type Engine = { id: string; label: string; containers: Container[] | null; error: string | null; df: DockerDf | null; df_ts: number | null };
export type Volume = { mount: string; label: string; fs: string; kind: string; removable: boolean; total: number; free: number };
export type Vhdx = { owner: string; path: string; allocated: number; logical: number; sparse: boolean; used: number | null; reclaimable: number | null };
/** A graphics card; format in gpu.rs. `procs`: name, % of its busiest engine, bytes, that engine. */
export type Gpu = {
  name: string; integrated: boolean; util: number; used: number; total: number; temp: number | null; fan: number | null; power: number | null; clock: number | null;
  engines: Record<string, number>; procs: [string, number, number, string][];
};
/** Disks and network, bytes per second; `busy`: % of the busiest disk. */
export type Io = { busy: number; read: number; write: number; down: number; up: number };
export type GpuPoint = { ts: number; gpus: Gpu[] };
export type Snapshot = {
  ts: number;
  modules: Settings["modules"];
  windows?: { mem: WinMem; cpu: { total: number; cores: number[]; name: string | null; physical: number | null; uptime: number; temp: number | null } | null; groups: ProcGroup[]; gpus: Gpu[] | null; io: Io | null; hogs: Hog[]; priority: { slowing: boolean; changed: number; denied: string[] } };
  wsl: { installed: boolean; distros: Distro[]; vm?: Vm; per_distro: PerDistro[] };
  docker?: { engines: Engine[] };
  storage?: { volumes: Volume[]; vhdx: Vhdx[]; scans: Record<string, number> };
};
export type Settings = {
  language: "fr" | "en";
  theme: "system" | "light" | "dark";
  /** main and second colour of the app, #rrggbb */
  accent: [string, string];
  backdrop: "neutral" | "tint" | "contrast";
  background: boolean;
  autostart: boolean;
  start_minimized: boolean;
  interval_fg_ms: number;
  interval_bg_ms: number;
  proc_history_secs: number;
  modules: { ram_windows: boolean; ram_wsl: boolean; docker: boolean; storage: boolean; programs: boolean };
  scan_modes: Record<string, string>;
  scan_every_hours: number;
  exclusions: string[];
  alerts: { enabled: boolean; wsl_total_gb: number; wsl_cache_gb: number; disk_free_pct: number; vhdx_bloat_gb: number };
  retention_days: number;
  ai: { agent: AgentId; choices: Partial<Record<AgentId, { model: string; effort: string }>>; access: Access; distro: string; confirm: Partial<Record<Sensitive, boolean>> };
  mcp: { enabled: boolean; port: number; actions: boolean };
  programs: ProgramsCfg;
  cpu: { hog_pct: number; hog_minutes: number; chart_pct: number; hog_ignored: string[]; protect: string[]; slow: string[] };
  profiles: Profile[];
  rules: Rule[];
  ignored: string[];
};
/** Automatic task (rules.rs): when `metric` stays above `above` for `minutes`, do `action`. */
export type Rule = { id: string; enabled: boolean; metric: "ram" | "cpu" | "wsl_cache"; above: number; minutes: number; action: "notify" | "drop_caches" | "profile"; profile: string };
/** Colours and background of the app (accent.ts). */
export type Look = Pick<Settings, "accent" | "backdrop">;
/** Usage profile (profiles.rs). */
export type Profile = {
  id: string; name: string; icon: string; /** look of the app while it is active; null = the one of the settings */ style: Look | null; quit: string[]; launch: { path: string; name: string; process: string; args: string; close: boolean }[];
  containers: { name: string; project: boolean; op: string }[]; docker: string; wsl: string; distros: string[]; idle_minutes: number; drop_caches: boolean;
  protect: string[]; slow: string[]; commands: { name: string; line: string; leave: boolean }[]; shortcut: string; no_confirm: boolean;
};
export type ProfileStep = { key: string; kind: string; name: string; state: "do" | "ask" | "skip"; why: string };
export type StepResult = { kind: string; name: string; ok: boolean; error?: string | null };
export type ProfilesState = { saved: { active: string; since: number }; shortcuts: Record<string, string> };
export type ProgramsCfg = {
  show_system: boolean; allow_critical: boolean; prefetch: boolean; candidates: boolean; idle_days: number; min_size_gb: number;
  recent_days: number; toolchains: boolean; winget: boolean; winget_every: "manual" | "auto" | "daily" | "weekly";
  quiet: boolean; restore_point: boolean; leftovers: boolean;
};
export type Risk = "ok" | "info" | "warn" | "danger" | "critical";
export type Reason = { level: Risk; code: string; n: unknown };
export type Program = {
  key: string; name: string; publisher: string; version: string; source: "win32" | "store"; scope: "machine" | "user";
  installed: number | null; installed_src: "registry" | "key" | "store"; estimated: number; location: string | null;
  uninstall: string | null; quiet: string | null; msi: string | null; system: boolean; no_remove: boolean; update: boolean;
  parent: string | null; family: string | null; framework: boolean;
  size: number; size_measured: boolean; last_used: number | null; last_used_src: "devres" | "userassist" | "prefetch" | null;
  used_by: { key: string; name: string; strict: boolean; why: string }[]; depends_on: { key: string; name: string }[];
  runtime: string | null; toolchain: string | null; hidden: boolean; blocked: boolean; risk: Risk; reasons: Reason[];
};
export type Toolchain = { family: string; keep: string; extra: number; items: { key: string; name: string; version: string; size: number; last_used: number | null; risk: Risk }[] };
export type ProgramsList = {
  ts: number; items: Program[]; since: number | null; toolchains: Toolchain[]; prefetch_ts: number | null; userassist: boolean;
  android: { kind: string; name: string; path: string; size: number; mtime: number }[];
};
export type WingetUpdate = { name: string; id: string; version: string; available: string };
export type AgentId = "claude" | "codex" | "antigravity";
/** What the agent may do: approve everything, its own safety checks, or no question at all. */
export type Access = "ask" | "auto" | "full";
export type Limit = { minutes: number | null; used: number; resets_at: number | null; name: string | null };
/** What an agent says about itself (agents.rs); `error`: agent_missing, not_signed_in, or its own words. */
export type AgentInfo = {
  models?: { value: string; id?: string; name: string; efforts?: string[] | null; default?: boolean; effort?: string }[];
  defaults?: { model: string | null; effort: string | null } | null; limits?: Limit[] | null; error?: string | null; checked_at?: number;
};
export type AgentsInfo = Partial<Record<AgentId, AgentInfo>>;
export type Sensitive = "wsl_stop" | "force_kill" | "docker_volume" | "duplicates";
export type Action =
  | { type: "drop_caches" }
  | { type: "docker"; engine: string; kind: string; id: string; op: string }
  | { type: "systemctl"; distro: string; unit: string; action: string }
  | { type: "sparse"; distro: string }
  | { type: "compact"; path: string }
  | { type: "clean"; distro: string; path: string }
  | { type: "trash"; path: string; duplicate?: boolean }
  | { type: "fstrim"; distro: string }
  | { type: "win_kill"; name: string }
  | { type: "kill"; distro: string; pid: number }
  | { type: "uninstall"; key: string };
export type Candidate = { id: string; kind: string; resource: "ram" | "disk"; label: string; detail: string; gain: number; idle_secs: number | null; action: Action };
/** An Atlas action the assistant wants to run (Candidate + policy). */
export type Offer = Omit<Candidate, "action"> & { action: Action | { type: "win_close" | "priority"; name: string }; cpu?: number | null; level: "safe" | "risky" | "sensitive"; category: Sensitive | "unknown" | null; confirm: boolean; reason?: string };
export type Question = { question: string; header?: string; multiSelect?: boolean; options?: { label: string; description?: string }[] };
/** The agent waits for this answer. */
export type Ask = { id: string; kind: "permission" | "question" | "plan"; act: "edit" | "command" | "other"; tool: string; detail: string; paths: string[]; questions: Question[] | null };
export type AiTool = { tool: string; act: string; title: string; status: "running" | "done" | "failed"; output?: string; diffs?: { path: string; diff: string }[] };
export type AiPlan = { summary: string; items: Offer[]; results: ExecResult[]; running: string[]; waiting: boolean };
export type AiEntry = { key: string } & (
  | { kind: "user" | "text" | "error"; data: { text: string } }
  | { kind: "notice"; data: { code: string; text?: string } }
  | { kind: "tool"; data: AiTool }
  | { kind: "plan"; data: AiPlan }
  | { kind: "profile"; data: { summary: string; profile: Profile } }
  | { kind: "switch"; data: { id: string; name: string | null } }
  | { kind: "rule"; data: { summary: string; rule: Rule } });
/** The conversation (ai.rs); state "" = nothing runs. */
export type AiState = { state: "" | "working" | "waiting"; asks: Ask[]; context: number; context_window: number | null };
export type ExecResult = { id: string; label?: string; ok: boolean; declined?: boolean; error?: string; estimated?: number; measured?: number | null; undo?: "first" | "slow" | "normal" | null };
export type Cleanup = { ts: number; kind: string; label: string; gain: number; source: "app" | "ai" | "mcp" | "auto" };
export type TreeNode = { name: string; path: string | null; size: number; dir?: boolean; children?: TreeNode[]; color?: string; sub?: string; icon?: string };
export type Sample = { ts: number; win_used: number; win_total: number; standby: number; compressed: number; wsl_real: number; wsl_cache: number; docker_mem: number; cpu: number | null };

/** Processes recorded at a past moment: [source, name, bytes, cpu % of the machine or null, details?]; format in history.rs add_proc_sample. */
export type PastProcs = { ts: number; procs: [string, string, number, number | null, number[]?][] };
/** CPU at one moment: the machine, each core, each program ("source:name"). */
export type CpuPoint = { ts: number; total: number; temp: number | null; cores: number[]; procs: Record<string, number> };
/** The last 3 minutes, one point per snapshot, for the live charts. */
export const cpuTrail: CpuPoint[] = [];
export const gpuTrail: GpuPoint[] = [];
export const ioTrail: (Io & { ts: number })[] = [];
/** Memory at one moment, with each program ("source:name": bytes; "s:kernel", "k:" = WSL cache). No program in the oldest records. */
export type MemPoint = Sample & { procs: Record<string, number> };
export const memTrail: MemPoint[] = [];
function trace(s: Snapshot) {
  if (s.windows?.gpus && gpuTrail[gpuTrail.length - 1]?.ts !== s.ts) {
    gpuTrail.push({ ts: s.ts, gpus: s.windows.gpus });
    while (gpuTrail[0].ts < s.ts - 180) gpuTrail.shift();
  }
  if (s.windows?.io && ioTrail[ioTrail.length - 1]?.ts !== s.ts) {
    ioTrail.push({ ts: s.ts, ...s.windows.io });
    while (ioTrail[0].ts < s.ts - 180) ioTrail.shift();
  }
  const m = s.windows?.mem;
  if (m && memTrail[memTrail.length - 1]?.ts !== s.ts) {
    const procs: Record<string, number> = { "s:kernel": m.kernel, "k:": s.wsl.vm?.cache ?? 0 };
    s.windows!.groups.forEach((g) => { procs[`w:${g.name}`] = g.mem; });
    s.wsl.per_distro.forEach((d) => d.groups?.forEach((g) => { procs[`l:${d.name}:${g.name}`] = g.rss; }));
    let docker_mem = 0;
    s.docker?.engines.forEach((e) => e.containers?.filter((c) => c.state === "running").forEach((c) => { procs[`c:${e.label}:${c.name}`] = c.mem; docker_mem += c.mem; }));
    memTrail.push({ ts: s.ts, win_used: m.used, win_total: m.total, standby: m.standby, compressed: m.compressed, wsl_real: s.wsl.vm?.real ?? 0, wsl_cache: s.wsl.vm?.cache ?? 0, docker_mem, cpu: null, procs });
    while (memTrail[0].ts < s.ts - 180) memTrail.shift();
  }
  const cpu = s.windows?.cpu;
  if (!cpu || cpuTrail[cpuTrail.length - 1]?.ts === s.ts) return;
  const procs: Record<string, number> = {};
  const add = (k: string, v: number | null) => { if (v) procs[k] = v; };
  s.windows!.groups.forEach((g) => add(`w:${g.name}`, g.cpu));
  s.wsl.per_distro.forEach((d) => d.groups?.forEach((g) => add(`l:${d.name}:${g.name}`, g.cpu_pct)));
  s.docker?.engines.forEach((e) => e.containers?.forEach((c) => add(`c:${e.label}:${c.name}`, c.cpu_pct)));
  cpuTrail.push({ ts: s.ts, total: cpu.total, temp: cpu.temp, cores: cpu.cores, procs });
  while (cpuTrail[0].ts < s.ts - 180) cpuTrail.shift();
}

// Hook for the README recordings (scripts/demo): the capture script defines it to anonymize paths and names. Never set by the app.
const demo = <T,>(v: T): T => ((window as { __devresDemo?: (v: unknown) => unknown }).__devresDemo?.(v) as T) ?? v;

export const call = <T = unknown>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args).then(demo);

// ---------- live snapshot ----------
export function useSnapshot(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  useEffect(() => {
    call<Snapshot | null>("get_snapshot").then((s) => { if (s) { trace(s); setSnap(s); } });
    const un = listen<Snapshot>("snapshot", (e) => { const s = demo(e.payload); trace(s); setSnap(s); });
    return () => { un.then((f) => f()); };
  }, []);
  return snap;
}

export function useEvent<T>(name: string, fn: (p: T) => void) {
  useEffect(() => {
    const un = listen<T>(name, (e) => fn(demo(e.payload)));
    return () => { un.then((f) => f()); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [name]);
}

// ---------- formatting ----------
let LANG: "fr" | "en" = "fr";
export const setFormatLang = (l: "fr" | "en") => { LANG = l; };

export function bytes(n: number | null | undefined, digits = 1): string {
  if (n == null || !isFinite(n)) return "—";
  const units = LANG === "fr" ? ["o", "Ko", "Mo", "Go", "To"] : ["B", "KB", "MB", "GB", "TB"];
  let i = 0;
  let v = Math.abs(n);
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  const d = i < 2 ? 0 : v >= 100 ? 0 : digits;
  return `${(n < 0 ? -v : v).toLocaleString(LANG === "fr" ? "fr-FR" : "en-US", { maximumFractionDigits: d, minimumFractionDigits: d })} ${units[i]}`;
}

/** value and unit separately, for hero numbers */
export function bytesParts(n: number | null | undefined): [string, string] {
  const s = bytes(n);
  const i = s.lastIndexOf(" ");
  return i < 0 ? [s, ""] : [s.slice(0, i), s.slice(i + 1)];
}

/** "12,3 %" */
export const percent = (v: number) => `${v < 0.05 ? "0" : v.toFixed(v < 9.95 ? 1 : 0).replace(".", LANG === "fr" ? "," : ".")} %`;

export const decimal = (v: number) => v.toLocaleString(LANG === "fr" ? "fr-FR" : "en-US", { minimumFractionDigits: 1, maximumFractionDigits: 1 });

export function duration(secs: number | null | undefined): string {
  if (secs == null) return "—";
  const fr = LANG === "fr";
  if (secs < 60) return `${Math.round(secs)} s`;
  if (secs < 3600) return `${Math.round(secs / 60)} min`;
  if (secs < 86400) return `${Math.round(secs / 3600)} h`;
  const d = Math.round(secs / 86400);
  return fr ? `${d} j` : `${d} d`;
}

export function ago(ts: number | null | undefined): string {
  if (!ts) return "—";
  return duration(Date.now() / 1000 - ts);
}

export function date(ts: number | null | undefined): string {
  if (!ts) return "—";
  return new Date(ts * 1000).toLocaleDateString(LANG === "fr" ? "fr-FR" : "en-US", { day: "numeric", month: "short", year: "numeric" });
}

export const pct = (a: number, b: number) => (b > 0 ? Math.min(100, Math.max(0, (a / b) * 100)) : 0);
