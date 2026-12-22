import { Fragment, ReactNode, useEffect, useMemo, useState } from "react";
import { Check, ChevronRight, Cog, Container, Flame, History, Cpu, MemoryStick, Monitor, Power, Search, ServerOff, Sparkles, Terminal, X } from "lucide-react";
import { bytes, call, duration, MemPoint, memTrail, PastProcs, pct, percent, PerDistro, TreeNode } from "../api";
import { useSettings, useSnap } from "../App";
import { AskAi } from "../AiPanel";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, level, Meter, Seg, Stat, useRunner } from "../ui";
import { FileMap } from "../filemap";
import { AppLogo, useApps } from "../applist";
import { HistoryChart, Serie, Spark } from "../memchart";
import { average, bandSeries, bandsOf, MiniGrid, RestDialog, unnamed, useNameOf } from "../usage";
import { FreeRamTile } from "./Overview";

export type Show = { win: boolean; wsl: boolean; docker: boolean };
const SHOW_KEY = "devres.memory.show";
const loadShow = (): Show => {
  try { return { win: true, wsl: true, docker: true, ...JSON.parse(localStorage.getItem(SHOW_KEY) ?? "{}") }; } catch { return { win: true, wsl: true, docker: true }; }
};

/** What a block of the memory map stands for, to offer the matching action. */
type Meta =
  | { k: "win"; name: string; protected: boolean }
  | { k: "winp"; name: string; pid: number; protected: boolean }
  | { k: "wslp"; distro: string; pid: number; name: string }
  | { k: "distro"; name: string }
  | { k: "ct"; engine: string; id: string; name: string }
  | { k: "cache" };
type MemNode = TreeNode & { meta?: Meta; children?: MemNode[] };

const SMALL = 20 << 20; // smaller apps are merged into one "…" block so the map stays readable

/** Services systemd of a distro, and the button that stops it. */
function DistroServices({ d }: { d: PerDistro }) {
  const t = useT();
  const { run, busy } = useRunner();
  const services = d.services.filter((s) => s.mem > 0).slice(0, 40);
  return (
    <Card flush title={`${t("Services systemd")} · ${d.name}`} sub={`${d.services.length} ${t("services")}`} icon={<Cog size={16} />}
      right={
        <button className="btn sm" disabled={busy === "term"} onClick={() => run("term", () => call("distro_terminate", { name: d.name }), {
          confirm: { title: t("Arrêter {name} ?", { name: d.name }), body: t("Tous les processus de la distribution seront arrêtés (terminaux, serveurs, VS Code distant…)."), danger: true },
        })}><BusyIcon on={busy === "term"} icon={<Power size={14} />} />{t("Arrêter la distribution")}</button>
      }>
      <table className="table" style={{ marginTop: 12 }}>
        <thead><tr><th>{t("Service")}</th><th className="num">{t("Anonyme")}</th><th className="num">{t("Cache")}</th><th className="num">RAM</th><th /></tr></thead>
        <tbody>
          {services.map((s) => (
            <tr key={s.name}>
              <td className="name">{s.name}</td>
              <td className="num">{bytes(s.anon)}</td>
              <td className="num muted">{bytes(s.file)}</td>
              <td className="num"><div className="cell-bar"><Meter thin total={services[0].mem} parts={[[s.anon, "m2"], [s.file, "m3"]]} /><span>{bytes(s.mem)}</span></div></td>
              <td className="acts">
                {s.name.endsWith(".service") && (
                  <>
                    <button className="btn sm" disabled={busy === `s${s.name}`} onClick={() => run(`s${s.name}`, () => call("systemctl", { distro: d.name, unit: s.name, action: "stop" }), {
                      confirm: { title: t("Arrêter le service {name} ?", { name: s.name }), body: t("Le service s'arrête maintenant ; il redémarrera au prochain lancement de la distribution s'il est activé.") },
                    })}>{t("Arrêter")}</button>
                    <button className="btn sm danger" disabled={busy === `d${s.name}`} onClick={() => run(`d${s.name}`, () => call("systemctl", { distro: d.name, unit: s.name, action: "disable" }), {
                      confirm: { title: t("Désactiver {name} au démarrage ?", { name: s.name }), body: t("Le service ne démarrera plus avec la distribution. Vous pourrez le réactiver avec systemctl enable."), danger: true },
                    })}>{t("Désactiver")}</button>
                  </>
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  );
}

/** Kill / stop / drop buttons, shared by the map and the process list. */
export function useMemActions() {
  const t = useT();
  const { run, busy } = useRunner();
  return (m: Meta | undefined, small = false): ReactNode => {
    if (!m) return null;
    const cls = `btn sm ${small ? "icon " : ""}danger`;
    const k = JSON.stringify(m);
    switch (m.k) {
      case "win":
        return m.protected ? <span className="badge" title={t("Atlas ne ferme pas les processus système.")}>{t("Système")}</span> : (
          <button className="btn sm danger" disabled={busy === k} onClick={(e) => { e.stopPropagation(); run(k, () => call<number>("kill_windows", { name: m.name }), {
            confirm: { title: t("Fermer {name} ?", { name: m.name }), body: t("Tous les processus de l'application sont arrêtés immédiatement : le travail non enregistré est perdu."), danger: true },
            done: (n) => t("{n} processus arrêté(s)", { n }),
          }); }}><BusyIcon on={busy === k} icon={<X size={14} />} />{t("Fermer")}</button>
        );
      case "winp":
        return m.protected ? null : (
          <button className={cls} title={t("Tuer")} disabled={busy === k} onClick={(e) => { e.stopPropagation(); run(k, () => call("kill_windows", { name: m.name, pid: m.pid }), {
            confirm: { title: t("Tuer le processus {pid} ?", { pid: `${m.pid} (${m.name})` }), body: t("Le processus est arrêté immédiatement et perd son travail non enregistré."), danger: true },
          }); }}><BusyIcon on={busy === k} icon={<X size={14} />} />{!small && t("Tuer")}</button>
        );
      case "wslp":
        return (
          <button className={cls} title={t("Tuer")} disabled={busy === k} onClick={(e) => { e.stopPropagation(); run(k, () => call("kill_process", { distro: m.distro, pid: m.pid, force: false }), {
            confirm: { title: t("Tuer le processus {pid} ?", { pid: `${m.pid} (${m.name})` }), body: t("Le processus reçoit SIGTERM et peut perdre son travail non sauvegardé."), danger: true },
          }); }}><BusyIcon on={busy === k} icon={<X size={14} />} />{!small && t("Tuer")}</button>
        );
      case "distro":
        return (
          <button className="btn sm" disabled={busy === k} onClick={() => run(k, () => call("distro_terminate", { name: m.name }), {
            confirm: { title: t("Arrêter {name} ?", { name: m.name }), body: t("Tous les processus de la distribution seront arrêtés (terminaux, serveurs, VS Code distant…)."), danger: true },
          })}><BusyIcon on={busy === k} icon={<Power size={14} />} />{t("Arrêter la distribution")}</button>
        );
      case "ct":
        return (
          <button className="btn sm" disabled={busy === k} onClick={(e) => { e.stopPropagation(); run(k, () => call("docker_action", { engine: m.engine, kind: "container", id: m.id, op: "stop" }), {
            confirm: { title: t("Arrêter {name} ?", { name: m.name }), body: "" },
          }); }}><BusyIcon on={busy === k} icon={<Power size={14} />} />{t("Arrêter")}</button>
        );
      case "cache":
        return (
          <button className="btn sm" disabled={busy === k} onClick={() => run(k, () => call("drop_caches", { level: 3 }), {
            confirm: { title: t("Libérer la RAM ?"), body: t("Linux libère le cache disque de la VM. Rien n'est arrêté ; les prochains accès disque seront un peu plus lents le temps que le cache se reconstruise.") },
            done: () => t("RAM libérée"),
          })}><BusyIcon on={busy === k} icon={<Sparkles size={14} />} />{t("Vider le cache")}</button>
        );
      default:
        return null;
    }
  };
}

type Sub = { key: string; label: ReactNode; title?: string; pid: number; cpu: string; mem: number; meta?: Meta };
export type Row = { key: string; name: string; source: string; icon: ReactNode; count: number | null; cpu: string; cpuPct: number; mem: number; shared?: number; meta?: Meta; subs: Sub[] };
type Trail = { ts: number; procs: Record<string, number> }[];
type Sort = "mem" | "cpu" | "name";

/** `past`: the rows are a recorded moment (nothing to stop, no process count). */
/** `trail`: adds a mini chart per row, on its own scale but at least `floor`, so noise stays flat; `extra`: adds a column. */
export function ProcessTable({ rows, past, by = "mem", trail, floor = 5, extra }: { rows: Row[]; past?: string; by?: Sort; trail?: Trail; floor?: number; extra?: { head: string; cell: (r: Row) => ReactNode } }) {
  const t = useT();
  const { info } = useApps();
  const app = (r: Row) => (r.key[0] === "w" ? info(r.name) : undefined);
  const action = useMemActions();
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<Sort>(by);
  const [open, setOpen] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const shown = useMemo(() => {
    const f = q.trim().toLowerCase();
    const v = rows.filter((r) => !f || r.name.toLowerCase().includes(f) || app(r)?.name.toLowerCase().includes(f) || r.source.toLowerCase().includes(f) || r.subs.some((s) => String(s.pid) === f));
    return [...v].sort((a, b) => (sort === "name" ? a.name.localeCompare(b.name) : sort === "cpu" ? b.cpuPct - a.cpuPct : b.mem - a.mem));
  }, [rows, q, sort, info]);
  const maxMem = Math.max(1, ...rows.map((r) => r.mem));
  const n = rows.reduce((a, r) => a + (r.count ?? 1), 0);
  const list = all || q ? shown : shown.slice(0, 40);
  return (
    <Card flush title={past ? t("Processus · {time}", { time: past }) : t("Processus")} icon={past ? <History size={16} /> : <Cpu size={16} />}
      sub={past ? t("les plus gourmands à cet instant") : `${n} ${t("Processus").toLowerCase()} · ${rows.length} ${t("applications")}`}
      right={
        <div className="row" style={{ gap: 8 }}>
          <div className="search"><Search size={14} /><input className="input" placeholder={t("Nom, source ou PID")} value={q} onChange={(e) => setQ(e.target.value)} /></div>
          <Seg value={sort} onChange={setSort} options={[["mem", "RAM"], ["cpu", "CPU"], ["name", t("Nom")]]} />
        </div>
      }>
      <table className="table" style={{ marginTop: 12 }}>
        <thead><tr><th>{t("Application")}</th><th>{t("Source")}</th>{!past && <th className="num">{t("Processus")}</th>}{trail && <th>{t("Activité")}</th>}<th className="num" title={t("Part de tout le processeur du PC")}>CPU</th><th className="num">RAM</th>{extra && <th style={{ textAlign: "center" }}>{extra.head}</th>}<th /></tr></thead>
        <tbody>
          {list.map((r) => (
            <Fragment key={r.key}>
              <tr onClick={() => r.subs.length && setOpen(open === r.key ? null : r.key)} style={{ cursor: r.subs.length ? "pointer" : undefined }}>
                <td><span className="row" style={{ gap: 6 }}>
                  {r.subs.length ? <ChevronRight size={14} className={`chev ${open === r.key ? "open" : ""}`} /> : <span style={{ width: 14 }} />}
                  {r.key[0] === "w" && !r.key.endsWith("…") && <AppLogo small name={app(r)?.name ?? r.name} icon={app(r)?.icon} />}
                  <span className="name ellipsis" style={{ maxWidth: 320 }} title={r.name}>{app(r)?.name ?? r.name}</span>
                </span></td>
                <td><span className="row muted" style={{ gap: 6 }}>{r.icon}<span className="ellipsis" style={{ maxWidth: 180 }}>{r.source}</span></span></td>
                {!past && <td className="num">{r.count ?? "—"}</td>}
                {trail && <td><RowSpark r={r} trail={trail} floor={floor} /></td>}
                <td className="num muted">{r.cpu}</td>
                <td className="num">{r.mem > 0 && <div className="cell-bar"><Meter thin total={maxMem} parts={[[r.mem, r.key[0] === "w" ? "m1" : r.key[0] === "c" ? "m3" : "m2"]]} /><span>{bytes(r.mem)}</span></div>}</td>
                {extra && <td>{extra.cell(r)}</td>}
                <td className="acts">{r.meta?.k === "win" || r.meta?.k === "ct" ? action(r.meta, true) : null}</td>
              </tr>
              {open === r.key && r.subs.map((p) => (
                <tr key={p.key} style={{ background: "var(--surface-2)" }}>
                  <td colSpan={2} style={{ paddingLeft: 38 }}><div className="mono ellipsis" title={p.title} style={{ maxWidth: 560 }}>{p.label}</div></td>
                  <td className="num muted mono">{p.pid}</td>
                  {trail && <td />}
                  <td className="num muted">{p.cpu}</td>
                  <td className="num">{bytes(p.mem)}</td>
                  {extra && <td />}
                  <td className="acts">{action(p.meta, true)}</td>
                </tr>
              ))}
            </Fragment>
          ))}
        </tbody>
      </table>
      {shown.length === 0 && <Empty icon={<Search size={24} />} title={t("Aucun processus ne correspond")} />}
      {!all && !q && shown.length > list.length && (
        <div style={{ padding: "10px 18px" }}><button className="btn sm ghost" onClick={() => setAll(true)}>{t("Afficher les {n} autres", { n: shown.length - list.length })}</button></div>
      )}
    </Card>
  );
}

function RowSpark({ r, trail, floor }: { r: Row; trail: Trail; floor: number }) {
  const k = r.key[0] === "c" ? `c:${r.source.replace("Docker · ", "")}:${r.name}` : r.key;
  const v = trail.map((p) => p.procs[k] ?? 0);
  if (r.key === "w:…") return null;
  return <Spark ts={trail.map((p) => p.ts)} values={v} max={Math.max(floor, ...v)} label={r.name} />;
}

/** Live rows of the process table (Memory and CPU pages) and the sources behind them. */
export function useProcRows(show: Show) {
  const t = useT();
  const snap = useSnap();
  const vm = snap?.wsl.vm;
  const w = snap?.windows?.mem;
  const groups = snap?.windows?.groups ?? [];
  const per = snap?.wsl.per_distro ?? [];
  const engines = snap?.docker?.engines ?? [];
  const containers = engines.flatMap((e) => (e.containers ?? []).filter((c) => c.state === "running").map((c) => ({ ...c, engine: e.id, label: e.label })));
  const dockerMem = containers.reduce((a, c) => a + c.mem, 0);
  // with Docker shown, the docker-desktop distro is its containers: counting both would show them twice
  // shortcut: a native dockerd inside a regular distro still counts its containers twice when both filters are on; fine until someone runs that setup
  const distros = per.filter((d) => d.ok && !(show.docker && d.name === "docker-desktop"));

  const rows: Row[] = [
    ...(show.win ? groups.map((g): Row => ({
      key: `w:${g.name}`, name: g.name, source: "Windows", icon: <Monitor size={13} />, count: g.count, cpu: percent(g.cpu), cpuPct: g.cpu, mem: g.mem, shared: g.shared,
      meta: { k: "win", name: g.name, protected: g.protected },
      subs: g.procs.map((p) => ({ key: String(p.pid), label: <>PID {p.pid}<span className="muted"> · {t("lancé depuis")} {duration(p.secs)}</span></>, pid: p.pid, cpu: percent(p.cpu), mem: p.mem, meta: { k: "winp", name: g.name, pid: p.pid, protected: g.protected } })),
    })) : []),
    ...(show.wsl ? distros.flatMap((d) => d.groups.map((g): Row => ({
      key: `l:${d.name}:${g.name}`, name: t(g.name), source: d.name, icon: <Terminal size={13} />, count: g.count, cpu: g.cpu_pct == null ? "—" : percent(g.cpu_pct), cpuPct: g.cpu_pct ?? -1, mem: g.rss,
      subs: g.procs.map((p) => ({ key: String(p.pid), label: p.cmd || p.name, title: p.cmd, pid: p.pid, cpu: p.cpu_pct == null ? "—" : percent(p.cpu_pct), mem: p.rss, meta: { k: "wslp", distro: d.name, pid: p.pid, name: p.name } })),
    }))) : []),
    ...(show.docker ? containers.map((c): Row => ({
      key: `c:${c.id}`, name: c.name, source: `Docker · ${c.label}`, icon: <Container size={13} />, count: null, cpu: c.cpu_pct == null ? "—" : percent(c.cpu_pct), cpuPct: c.cpu_pct ?? -1, mem: c.mem,
      meta: { k: "ct", engine: c.engine, id: c.id, name: c.name }, subs: [],
    })) : []),
  ];
  return { vm, w, groups, containers, dockerMem, distros, rows };
}

/** What was recorded at the moment clicked on the chart: undefined while loading the first one, null when there is nothing. */
export function usePast(picked: { ts: number; span: number } | null) {
  const [past, setPast] = useState<PastProcs | null | undefined>(undefined);
  useEffect(() => {
    if (!picked) { setPast(undefined); return; }
    let live = true;
    call<PastProcs | null>("processes_at", { ts: picked.ts, span: picked.span }).then((p) => live && setPast(p), () => live && setPast(null));
    return () => { live = false; };
  }, [picked]);
  return past;
}

export function useWhen() {
  const locale = useSettings().settings.language === "fr" ? "fr-FR" : "en-US";
  return (ts: number) => new Date(ts * 1000).toLocaleString(locale, { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", second: "2-digit" });
}

/** The process list recorded at that moment. */
export function PastProcesses({ past, show, by }: { past: PastProcs | null | undefined; show: Show; by?: Sort }) {
  const t = useT();
  const when = useWhen();
  if (past === undefined) return <div className="skeleton" style={{ height: 200 }} />;
  if (!past) return <Card><Empty icon={<History size={24} />} title={t("Pas de détail pour cet instant")}>{t("Atlas ne tournait pas, ou n'enregistrait pas encore la liste des processus.")}</Empty></Card>;
  const rows = past.procs.filter(([src]) => src !== "k" && src !== "t" && src !== "s").map(([src, name, mem, cpu]): Row => {
    const [kind, where] = [src[0], src.slice(2)];
    return {
      key: `${src}:${name}`, name: name === "…" ? t("Petites applications regroupées") : kind === "l" ? t(name) : name, mem, count: null, subs: [],
      source: kind === "w" ? "Windows" : kind === "c" ? `Docker · ${where}` : where,
      icon: kind === "w" ? <Monitor size={13} /> : kind === "c" ? <Container size={13} /> : <Terminal size={13} />,
      cpu: cpu == null ? "—" : percent(cpu), cpuPct: cpu ?? -1,
    };
  }).filter((r) => (r.key[0] === "w" ? show.win : r.key[0] === "c" ? show.docker : show.wsl));
  return <ProcessTable rows={rows} past={when(past.ts)} by={by} />;
}

const sum = (c: MemNode[]) => c.reduce((a, n) => a + n.size, 0);

/** The Windows half of the map: apps, then the system with what belongs to no program. */
function winNodes(apps: MemNode[], system: MemNode[], kernel: number, shared: number, t: ReturnType<typeof useT>): MemNode[] {
  const own = (name: string, size: number): MemNode[] => (size > 0 ? [{ name, path: null, size }] : []);
  const sys = [...system, ...own(t("Noyau et pilotes"), kernel), ...own(t("Partagée entre programmes"), shared)];
  return [{ name: t("Apps Windows"), path: null, size: sum(apps), children: apps }, { name: t("Système Windows"), path: null, size: sum(sys), children: sys }];
}

/** What the chart shows of a moment: the memory of the sources checked, and who holds it. */
type View = { ts: number; at: MemPoint; total: number; procs: Record<string, number>; shared: number; programs: number };
function viewOf(p: MemPoint, show: Show): View {
  const all = Object.entries(p.procs ?? {}).filter(([k]) => !/^w:vmmem/i.test(k));
  const win = p.win_used - p.wsl_real - p.wsl_cache;
  const programs = all.filter(([k]) => k[0] === "w").reduce((a, [, v]) => a + v, 0);
  // Windows counts in no program what several use at once
  const shared = programs ? Math.max(0, win - programs - (p.procs["s:kernel"] ?? 0)) : 0;
  const shown = (k: string) => !k.endsWith(":…") && (k[0] === "w" || k[0] === "s" ? show.win : k[0] === "c" ? show.docker : show.wsl && !(show.docker && k.startsWith("l:docker-desktop:")));
  return {
    ts: p.ts, at: p, shared, programs,
    total: (show.win ? win : 0) + (show.wsl ? p.wsl_real - (show.docker ? p.docker_mem : 0) + p.wsl_cache : 0) + (show.docker ? p.docker_mem : 0),
    procs: Object.fromEntries([...all, ["s:shared", shared] as [string, number]].filter(([k, v]) => v > 0 && shown(k))),
  };
}

/** The memory map of a recorded moment: same blocks as the live one, without actions. */
function pastTree(past: PastProcs, show: Show, t: ReturnType<typeof useT>, nameOf: (k: string) => string, system: (name: string) => boolean, shared: number): MemNode {
  const app = ([, name, size, , parts]: PastProcs["procs"][number], tr: (s: string) => string): MemNode => {
    const big = (parts ?? []).map((mb, i): MemNode => ({ name: `${tr(name)} (${i + 1})`, path: null, size: mb * 2 ** 20 }));
    const rest = size - sum(big);
    return { name: name === "…" ? name : tr(name), path: null, size, children: big.length ? [...big, ...(rest > 2 ** 20 ? [{ name: "…", path: null, size: rest }] : [])] : undefined };
  };
  const from = (s: string) => past.procs.filter((p) => p[0] === s);
  const kids: MemNode[] = [];
  if (show.win) {
    const win = from("w").filter((p) => !/^vmmem/i.test(p[1]));
    const node = (p: PastProcs["procs"][number]) => app(p, (n) => nameOf(`w:${n}`));
    kids.push(...winNodes(win.filter((p) => !system(p[1])).map(node), win.filter((p) => system(p[1])).map(node), from("s")[0]?.[2] ?? 0, shared, t));
  }
  const inVm: MemNode[] = [];
  if (show.wsl) for (const src of new Set(past.procs.map((p) => p[0]).filter((s) => s[0] === "l"))) {
    const fams = from(src).map((p) => app(p, t));
    inVm.push({ name: src.slice(2), path: null, size: sum(fams), children: fams });
  }
  if (show.docker) {
    const cs = past.procs.filter((p) => p[0][0] === "c").map((p) => app(p, (s) => s));
    if (cs.length) inVm.push({ name: t("Conteneurs Docker"), path: null, size: sum(cs), children: cs });
  }
  const cache = from("k")[0]?.[2];
  if (show.wsl && cache) inVm.push({ name: t("Cache WSL (récupérable)"), path: null, size: cache });
  if (inVm.length) kids.push({ name: t("VM WSL"), path: null, size: sum(inVm), children: inVm });
  return { name: "RAM", path: null, size: sum(kids), children: kids };
}

export default function Memory() {
  const t = useT();
  const snap = useSnap();
  const action = useMemActions();
  const [picked, setPicked] = useState<{ ts: number; span: number } | null>(null);
  const [show, setShowState] = useState<Show>(loadShow);
  const setShow = (s: Show) => { setShowState(s); localStorage.setItem(SHOW_KEY, JSON.stringify(s)); };
  const past = usePast(picked);
  const when = useWhen();
  const { vm, w, groups, containers, dockerMem, distros, rows } = useProcRows(show);

  const nameOf = useNameOf();
  const pct1 = useSettings().settings.cpu.chart_pct;
  const [by, setBy] = useState<"procs" | "groups">("procs");
  const [hist, setHist] = useState<MemPoint[] | null>(null); // null = live
  const [rest, setRest] = useState(false);
  const live = useMemo(() => [...memTrail], [picked ?? snap]); // stands still on the moment clicked
  const raw = hist ?? live;
  const view = useMemo(() => {
    const seen = new WeakMap<MemPoint, View>();
    return (p: MemPoint) => { let v = seen.get(p); if (!v) seen.set(p, (v = viewOf(p, show))); return v; };
  }, [show]);
  const points = useMemo(() => raw.map(view), [raw, view]);
  const ram = w?.total ?? 1;
  const bands = useMemo(() => bandsOf(points, () => true, (pct1 * ram) / 100), [points, pct1, ram]);
  // the moment clicked, the last 20 s when live, else the whole period
  const near = picked && points.length ? points.reduce((a, p) => (Math.abs(p.ts - picked.ts) < Math.abs(a.ts - picked.ts) ? p : a)) : undefined;
  const span = near ? [near] : hist ? points : points.filter((p) => p.ts > points[points.length - 1].ts - 20);
  const period = near ? when(near.ts) : hist ? t("moyenne de la période affichée") : t("moyenne des 20 dernières secondes");
  const others = average(unnamed(span, bands));
  const restTotal = span.length ? span.reduce((a, p) => a + Math.max(0, p.total - bands.reduce((b, x) => b + (x.on.has(p) ? p.procs[x.key] ?? 0 : 0), 0)), 0) / span.length : 0;
  const systemNames = new Set(groups.filter((g) => g.protected).map((g) => g.name.toLowerCase()));
  const system = (name: string) => systemNames.has(name.toLowerCase());
  const ts = points.map((p) => p.ts);
  const g = near ?? points[points.length - 1];
  // [name, bytes at a moment]: together they fill the RAM
  const layers: [string, (p: View) => number][] = [
    [t("Programmes Windows"), (p) => p.programs - (p.at.procs["w:Memory Compression"] ?? 0)], [t("Compression de la RAM"), (p) => p.at.procs["w:Memory Compression"] ?? 0],
    [t("Partagée entre programmes"), (p) => p.shared], [t("Noyau et pilotes"), (p) => p.at.procs["s:kernel"] ?? 0],
    [t("Programmes WSL"), (p) => p.at.wsl_real - p.at.docker_mem], [t("Conteneurs Docker"), (p) => p.at.docker_mem], [t("Cache WSL (récupérable)"), (p) => p.at.wsl_cache],
    [t("Cache Windows (récupérable)"), (p) => p.at.standby], [t("Libre"), (p) => p.at.win_total - p.at.win_used - p.at.standby],
  ];
  const biggest = groups.filter((x) => !x.protected).reduce<(typeof groups)[number] | undefined>((a, x) => (x.mem > (a?.mem ?? 0) ? x : a), undefined);
  const spark = (label: string, of: (p: View) => number, top?: number, levels?: [number, number]) => {
    const v = points.map(of);
    return v.length > 1 && <Spark ts={ts} values={v} max={top ?? Math.max(1, ...v)} levels={levels} label={label} />;
  };

  const series: Serie<MemPoint>[] = by === "procs" ? bandSeries(bands, view, t("Tout le reste"), nameOf) : [
    ...(show.win ? [{ key: "apps", name: t("Apps Windows"), color: "var(--s1)", get: (s) => s.win_used - s.wsl_real - s.wsl_cache } as Serie<MemPoint>] : []),
    ...(show.wsl ? [{ key: "real", name: t("Programmes WSL"), color: "var(--s2)", get: (s) => s.wsl_real - (show.docker ? s.docker_mem : 0) } as Serie<MemPoint>] : []),
    ...(show.docker ? [{ key: "docker", name: t("Conteneurs Docker"), color: "var(--s5)", get: (s) => s.docker_mem } as Serie<MemPoint>] : []),
    ...(show.wsl ? [{ key: "cache", name: t("Cache WSL (récupérable)"), color: "var(--s3)", get: (s) => s.wsl_cache } as Serie<MemPoint>] : []),
  ];

  const tree = useMemo((): MemNode => {
    if (picked && past) return pastTree(past, show, t, nameOf, system, near?.shared ?? 0);
    const kids: MemNode[] = [];
    if (show.win && w) {
      const nodes = (apps: typeof groups) => {
        const big: MemNode[] = apps.filter((g) => g.mem >= SMALL).map((g) => ({
          name: nameOf(`w:${g.name}`), path: null, size: g.mem, meta: { k: "win", name: g.name, protected: g.protected },
          children: g.procs.length > 1 ? g.procs.map((p): MemNode => ({ name: `${nameOf(`w:${g.name}`)} (${p.pid})`, path: null, size: p.mem, meta: { k: "winp", name: g.name, pid: p.pid, protected: g.protected } })) : undefined,
        }));
        const rest = apps.filter((g) => g.mem < SMALL);
        if (rest.length) big.push({ name: "…", path: null, size: rest.reduce((a, g) => a + g.mem, 0) });
        return big;
      };
      const all = groups.filter((g) => !/^vmmem/i.test(g.name));
      kids.push(...winNodes(nodes(all.filter((g) => !g.protected)), nodes(all.filter((g) => g.protected)), w.kernel, points[points.length - 1]?.shared ?? 0, t));
    }
    if ((show.wsl || show.docker) && vm) {
      const inVm: MemNode[] = [];
      if (show.wsl) {
        for (const d of distros) {
          const fams: MemNode[] = d.groups.map((g) => ({
            name: t(g.name), path: null, size: g.rss,
            children: g.procs.map((p): MemNode => ({ name: `${p.name} (${p.pid})`, path: p.cmd || null, size: p.rss, meta: { k: "wslp", distro: d.name, pid: p.pid, name: p.name } })),
          }));
          inVm.push({ name: d.name, path: null, size: sum(fams), children: fams, meta: { k: "distro", name: d.name } });
        }
      }
      if (show.docker && containers.length) {
        const cs: MemNode[] = containers.map((c) => ({ name: c.name, path: null, size: c.mem, meta: { k: "ct", engine: c.engine, id: c.id, name: c.name } }));
        inVm.push({ name: t("Conteneurs Docker"), path: null, size: sum(cs), children: cs });
      }
      if (show.wsl) inVm.push({ name: t("Cache WSL (récupérable)"), path: null, size: vm.cache, meta: { k: "cache" } });
      kids.push({ name: t("VM WSL"), path: null, size: sum(inVm), children: inVm });
    }
    return { name: "RAM", path: null, size: sum(kids), children: kids };
    // a past map must not be laid out again at each refresh: it would lose the zoom and the selection
  }, [picked && past ? past : snap, near?.shared, show.win, show.wsl, show.docker, t]);

  const kindOf = (n: TreeNode) => {
    const m = (n as MemNode).meta;
    if (n.name === "…") return t("Petites applications regroupées");
    switch (m?.k) {
      case "win": return t("Application Windows");
      case "winp": return t("Processus Windows");
      case "wslp": return t("Processus WSL");
      case "distro": return t("Distribution WSL");
      case "ct": return t("Conteneur Docker");
      case "cache": return t("Cache disque Linux, récupérable");
      default: return n.children?.length ? t("Groupe") : "";
    }
  };

  const toggle = (k: keyof Show, icon: ReactNode, label: string) => (
    <button key={k} className={`chip ${show[k] ? "on" : "dim"}`} aria-pressed={show[k]} onClick={() => setShow({ ...show, [k]: !show[k] })}>
      {show[k] ? <Check size={13} /> : icon}{label}
    </button>
  );
  const nothing = !show.win && !show.wsl && !show.docker;
  const wslDown = (show.wsl || show.docker) && !vm;

  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Mémoire")}</h1><p>{w ? `${bytes(w.used)} ${t("utilisée sur")} ${bytes(w.total)} · ${t("{a} réservés par les programmes sur {b} possibles", { a: bytes(w.committed), b: bytes(w.commit_limit) })}` : t("Collecte en cours…")}</p></div>
        <div className="actions">
          {toggle("win", <Monitor size={13} />, "Windows")}
          {toggle("wsl", <Terminal size={13} />, "WSL")}
          {toggle("docker", <Container size={13} />, "Docker")}
          <AskAi q={t("Ma RAM : qu'est-ce qui l'occupe, et que peut-on libérer sans risque ?")} />
        </div>
      </div>

      <div className="grid g5">
        <Stat tone={level(w ? pct(w.used, w.total) : 0)} label={t("RAM utilisée")} icon={<MemoryStick size={15} />} value={w?.used} hint={w ? `${Math.round(pct(w.used, w.total))} % · ${bytes(w.available)} ${t("disponibles")}` : "—"}
          back={spark(t("RAM utilisée"), (p) => p.at.win_used, ram, [ram * 0.5, ram * 0.8])} />
        <Stat label={t("App la plus gourmande")} icon={<Flame size={15} />} value={biggest?.mem} hint={biggest ? nameOf(`w:${biggest.name}`) : "—"}
          back={biggest && spark(biggest.name, (p) => p.at.procs?.[`w:${biggest.name}`] ?? 0)} />
        <Stat label={t("VM WSL")} icon={<Terminal size={15} />} value={w?.vmmem} back={vm && spark(t("VM WSL"), (p) => p.at.wsl_real + p.at.wsl_cache)}
          hint={vm ? `${bytes(vm.real)} ${t("de programmes")}${vm.swap_used ? ` · swap ${bytes(vm.swap_used)}` : ""}` : t("WSL arrêté")} />
        <Stat label={t("Conteneurs Docker")} icon={<Container size={15} />} value={snap?.docker ? dockerMem : undefined} back={snap?.docker && spark(t("Conteneurs Docker"), (p) => p.at.docker_mem)}
          hint={snap?.docker ? `${containers.length} ${t("en cours")}` : t("Docker non détecté")} />
        <FreeRamTile />
      </div>

      {nothing ? (
        <div className="mt"><Card><Empty icon={<MemoryStick size={24} />} title={t("Cochez Windows, WSL ou Docker pour afficher la mémoire.")} /></Card></div>
      ) : (
        <div className="stack mt">
          <HistoryChart title={t("Qui utilise la mémoire")} series={series} max={w?.total} fmt={(v) => bytes(v, 1)} height="clamp(260px, 38vh, 460px)"
            right={<Seg value={by} onChange={setBy} options={[["procs", t("Programmes")], ["groups", t("Groupes")]]} />}
            live={live} load={(secs, to) => call<MemPoint[]>("mem_history", { secs, to })} onData={setHist} clickable={by === "procs" ? "rest" : undefined} onSerie={() => setRest(true)}
            picked={picked?.ts} onPick={(ts, span) => setPicked(ts == null ? null : { ts, span })} />

          {rest && <RestDialog list={others} total={restTotal} when={period} nameOf={nameOf} fmt={(v) => bytes(v)} onClose={() => setRest(false)}
            note={t("{n} programmes sous {min} % de la RAM (seuil réglable dans les Paramètres)", { n: others.length, min: pct1 })} leftNote={t("programmes trop petits pour être enregistrés un par un, et système Linux")} />}

          {g && <MiniGrid title={t("Répartition de la RAM")} icon={<MemoryStick size={16} />} ts={ts} picked={picked?.ts}
            sub={near ? t("à l'instant choisi") : t("ce qui remplit la mémoire du PC, cache et place libre compris")}
            items={layers.filter(([, of]) => points.some((p) => of(p) > 0)).map(([name, of]) => ({ name, value: 0, text: bytes(Math.max(0, of(g))), values: points.map((p) => (Math.max(0, of(p)) / ram) * 100) }))} />}


          {!picked && wslDown && (
            <Card><Empty icon={<ServerOff size={24} />} title={snap?.wsl.installed ? t("WSL ne tourne pas") : t("WSL n'est pas installé")}>{snap?.wsl.installed && t("Aucune distribution n'est démarrée.")}</Empty></Card>
          )}

          {!(picked && past === null) && <Card title={picked && past ? t("Carte de la mémoire · {time}", { time: when(past.ts) }) : t("Carte de la mémoire")} sub={bytes(tree.size)} icon={picked ? <History size={16} /> : undefined}>
            {tree.size > 0 ? (
              <FileMap root={tree} height={460} kindOf={kindOf}
                help={t("Survolez un bloc pour le détail, cliquez pour le sélectionner et agir, double-cliquez pour entrer dans un groupe, clic droit pour le masquer.")}
                actions={(n) => action((n as MemNode).meta)} />
            ) : <div className="skeleton" style={{ height: 300 }} />}
          </Card>}

          {picked ? <PastProcesses past={past} show={show} /> : (<>
          <ProcessTable rows={rows} trail={live} floor={2 ** 20}
            extra={{ head: t("Partagée"), cell: (r) => <span className="muted" title={t("Mémoire que ce programme utilise avec d'autres, en plus de la sienne")}>{r.shared ? bytes(r.shared) : ""}</span> }} />

          {show.wsl && distros.filter((d) => d.services.length > 0).map((d) => <DistroServices key={d.name} d={d} />)}
          </>)}
        </div>
      )}
    </div>
  );
}
