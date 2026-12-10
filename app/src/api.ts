import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";

// ---------- types (mirror of the Rust JSON) ----------
export type WinMem = { total: number; available: number; used: number; standby: number; modified: number; committed: number; commit_limit: number; compressed: number; vmmem: number };
export type WinProc = { pid: number; mem: number; cpu: number; secs: number };
export type ProcGroup = { name: string; count: number; mem: number; cpu: number; cpu_total: number; protected: boolean; procs: WinProc[] };
export type Distro = { name: string; running: boolean; version: number; default: boolean };
export type LinuxProc = { pid: number; name: string; cmd: string; rss: number; cpu: number };
export type LinuxGroup = { name: string; count: number; rss: number; cpu: number; procs: LinuxProc[] };
export type Service = { name: string; mem: number; anon: number; file: number; cpu_usec: number };
export type PerDistro = { name: string; ok: boolean; error?: string; groups: LinuxGroup[]; services: Service[]; df: { total: number; used: number; free: number } | null; docker_sock: boolean; uptime: number };
export type Vm = { total: number; free: number; available: number; cache: number; real: number; slab: number; swap_total: number; swap_used: number };
export type Container = { id: string; name: string; image: string; state: string; status: string; project: string | null; created: number; mem: number; anon: number; file: number; cpu_ns: number };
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
export type Snapshot = {
  ts: number;
  modules: Settings["modules"];
  windows?: { mem: WinMem; groups: ProcGroup[] };
  wsl: { installed: boolean; distros: Distro[]; vm?: Vm; per_distro: PerDistro[] };
  docker?: { engines: Engine[] };
  storage?: { volumes: Volume[]; vhdx: Vhdx[]; scans: Record<string, number> };
};
export type Settings = {
  language: "fr" | "en";
  theme: "system" | "light" | "dark";
  background: boolean;
  autostart: boolean;
  start_minimized: boolean;
  interval_fg_ms: number;
  interval_bg_ms: number;
  modules: { ram_windows: boolean; ram_wsl: boolean; docker: boolean; storage: boolean; programs: boolean };
  scan_modes: Record<string, string>;
  scan_every_hours: number;
  exclusions: string[];
  alerts: { enabled: boolean; wsl_total_gb: number; wsl_cache_gb: number; disk_free_pct: number; vhdx_bloat_gb: number };
  retention_days: number;
  ai: {
    provider: "claude" | "openai" | "ollama"; model: string; ollama_url: string; masking: "strict" | "args";
    autonomy: Autonomy; confirm: Partial<Record<Sensitive, boolean>>;
  };
  mcp: { enabled: boolean; port: number; actions: boolean };
  programs: ProgramsCfg;
  ignored: string[];
};
export type ProgramsCfg = {
  show_system: boolean; allow_critical: boolean; prefetch: boolean; candidates: boolean; idle_days: number; min_size_gb: number;
  recent_days: number; toolchains: boolean; ai: boolean; winget: boolean; winget_every: "manual" | "auto" | "daily" | "weekly";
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
export type Autonomy = "ask" | "safe" | "all";
export type Sensitive = "wsl_stop" | "docker_volume" | "duplicates";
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
/** A suggestion the assistant put in its plan (Candidate + policy). */
export type Offer = Candidate & { level: "safe" | "risky" | "sensitive"; category: Sensitive | "unknown" | null; confirm: boolean; reason?: string };
export type AiEvent = { type: "text"; text: string } | { type: "tool"; name: string } | { type: "plan"; summary: string; items: Offer[] };
export type ExecResult = { id: string; label?: string; ok: boolean; error?: string; estimated?: number; measured?: number | null };
export type Cleanup = { ts: number; kind: string; label: string; gain: number; source: "app" | "ai" | "mcp" };
export type TreeNode = { name: string; path: string | null; size: number; dir?: boolean; children?: TreeNode[]; color?: string; sub?: string; icon?: string };
export type Sample = { ts: number; win_used: number; win_total: number; standby: number; compressed: number; wsl_real: number; wsl_cache: number; docker_mem: number };

// Hook for the README recordings (scripts/demo): the capture script defines it to anonymize paths and names. Never set by the app.
const demo = <T,>(v: T): T => ((window as { __devresDemo?: (v: unknown) => unknown }).__devresDemo?.(v) as T) ?? v;

export const call = <T = unknown>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args).then(demo);

// ---------- live snapshot ----------
export function useSnapshot(): Snapshot | null {
  const [snap, setSnap] = useState<Snapshot | null>(null);
  useEffect(() => {
    call<Snapshot | null>("get_snapshot").then((s) => s && setSnap(s));
    const un = listen<Snapshot>("snapshot", (e) => setSnap(demo(e.payload)));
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
