import { ReactNode, useEffect, useMemo, useState } from "react";
import { ArrowRight, Check, Cpu, Flame, Gpu as GpuIcon, HardDrive, MemoryStick, Sparkles, Terminal, Thermometer, Trash2, Wifi } from "lucide-react";
import { bytes, bytesParts, call, Candidate, cpuTrail, decimal, duration, gpuTrail, ioTrail, memTrail, pct, percent } from "../api";
import { Page, useNav, useSettings, useSnap } from "../App";
import { AppLogo, useApps } from "../applist";
import { Activity } from "../activity";
import { AskAi } from "../AiPanel";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, heat, level, Meter, Seg, Stat, useRunner } from "../ui";
import { Spark } from "../memchart";
import { average, useNameOf } from "../usage";
import { CandidateRow } from "./Candidates";
import { mainGpu } from "./Gpu";

export function useCandidates() {
  const snap = useSnap();
  const [items, setItems] = useState<Candidate[] | null>(null);
  const [observed, setObserved] = useState(0);
  const reload = () => call<{ items: Candidate[]; observed_secs: number }>("get_candidates").then((r) => { setItems(r.items); setObserved(r.observed_secs); });
  const ready = !!snap;
  useEffect(() => { if (ready) reload(); }, [ready]);
  return { items, observed, reload };
}

/** Hero tile that drops the WSL page cache after a confirmation. */
export function FreeRamTile({ onDone }: { onDone?: () => void }) {
  const t = useT();
  const vm = useSnap()?.wsl.vm;
  const { run, busy } = useRunner();
  const drop = () =>
    run("drop", () => call("drop_caches", { level: 3 }), {
      confirm: { title: t("Libérer la RAM ?"), body: t("Linux libère le cache disque de la VM. Rien n'est arrêté ; les prochains accès disque seront un peu plus lents le temps que le cache se reconstruise.") },
      done: () => { onDone?.(); return t("RAM libérée"); },
    });
  return (
    <Stat hero label={t("Libérer la RAM")} icon={<BusyIcon on={busy === "drop"} icon={<Sparkles size={15} />} />} value={vm?.cache}
      back={vm && memTrail.length > 1 && <Spark ts={memTrail.map((p) => p.ts)} values={memTrail.map((p) => p.wsl_cache)} max={Math.max(1, ...memTrail.map((p) => p.wsl_cache)) * 1.4} label={t("Libérer la RAM")} />}
      hint={vm ? t("Cache WSL · cliquer pour vider") : t("WSL arrêté")} onClick={drop} disabled={!vm || busy === "drop"} />
  );
}

/** Rate of a disk or a network: number and unit apart. */
const rate = (v: number): [string, string] => { const [n, u] = bytesParts(v); return [n, `${u}/s`]; };
const rateText = (v: number) => rate(v).join(" ");
/** Points of the last 20 s: steadier than the last one alone. */
const recent = <T extends { ts: number }>(l: T[]) => l.filter((p) => p.ts > l[l.length - 1].ts - 20);

/** Card of one part of the PC, opens its page: big percentage with its chart fading behind it, and what weighs the most on a plain strip. */
function Dial({ label, icon, value, sub, temp, chart, foot, onClick }: { label: string; icon: ReactNode; value?: number; sub?: ReactNode; /** °C */ temp?: number | null; chart?: ReactNode; /** logo, name, amount */ foot?: [ReactNode, ReactNode, ReactNode]; onClick: () => void }) {
  return (
    <button type="button" className="card stat clickable dial" style={{ ["--lv" as string]: `var(--${level(value ?? 0)})` }} onClick={onClick}>
      <div className="dial-head">
        <span className="dial-ic">{icon}</span><span className="ellipsis">{label}</span>
        {temp != null && <span className={`dial-temp ${heat(temp)}`}><Thermometer size={14} />{Math.round(temp)} °C</span>}
        <ArrowRight size={15} className="go" />
      </div>
      <div className="dial-mid">
        {chart && <div className="dial-chart">{chart}</div>}
        <div className="dial-value">{value == null ? "—" : Math.round(value)}{value != null && <small>%</small>}</div>
        <div className="dial-sub">{sub}</div>
      </div>
      <div className="dial-foot">{foot && <>{foot[0]}<span className="grow ellipsis">{foot[1]}</span><b>{foot[2]}</b></>}</div>
    </button>
  );
}

type By = "all" | "cpu" | "mem" | "gpu";
/** The programs that weigh the most now, on the three parts at once. */
function TopPrograms() {
  const t = useT();
  const snap = useSnap();
  const go = useNav();
  const nameOf = useNameOf();
  const { info } = useApps();
  const [by, setBy] = useState<By>("all");
  const rows = useMemo(() => {
    if (!cpuTrail.length || !memTrail.length) return [];
    const ram = snap?.windows?.mem.total ?? 1;
    const m = new Map<string, { cpu: number; mem: number; gpu: number }>();
    const put = (k: string, x: "cpu" | "mem" | "gpu", v: number) => {
      // memory that belongs to no program
      if (k[0] === "s" || k[0] === "k" || k === "w:Memory Compression") return;
      const r = m.get(k) ?? { cpu: 0, mem: 0, gpu: 0 };
      r[x] = v;
      m.set(k, r);
    };
    average(recent(cpuTrail)).forEach(([k, v]) => put(k, "cpu", v));
    average(recent(memTrail)).forEach(([k, v]) => put(k, "mem", v));
    if (gpuTrail.length) average(recent(gpuTrail).map((p) => {
      const procs: Record<string, number> = {};
      p.gpus.forEach((g) => g.procs.forEach(([n, u]) => { procs[`w:${n}`] = Math.max(procs[`w:${n}`] ?? 0, u); }));
      return { procs };
    })).forEach(([k, v]) => put(k, "gpu", v));
    const weight = (r: { cpu: number; mem: number; gpu: number }) => (by === "all" ? r.cpu + r.gpu + (r.mem / ram) * 100 : r[by]);
    return [...m].map(([key, r]) => ({ key, ...r })).sort((a, b) => weight(b) - weight(a)).slice(0, 8);
  }, [snap, by]);
  const max = { cpu: Math.max(5, ...rows.map((r) => r.cpu)), mem: Math.max(1, ...rows.map((r) => r.mem)), gpu: Math.max(5, ...rows.map((r) => r.gpu)) };
  const cell = (v: number, k: "cpu" | "mem" | "gpu", c: string) => <td className="num"><div className={`cell-bar ${v ? "" : "muted"}`}><Meter thin total={max[k]} parts={[[v, c]]} /><span>{k === "mem" ? bytes(v) : percent(v)}</span></div></td>;
  return (
    <Card flush title={t("Programmes les plus gourmands")} icon={<Flame size={16} />}
      right={<><Seg value={by} onChange={setBy} options={[["all", t("Tout")], ["cpu", t("Processeur")], ["mem", "RAM"], ["gpu", t("Graphique")]]} />
        <button className="btn ghost sm" onClick={() => go(by === "mem" ? "memory" : by === "gpu" ? "gpu" : "cpu")}>{t("Détails")}<ArrowRight size={14} /></button></>}>
      {rows.length ? (
        <table className="table ov-top" style={{ marginTop: 12 }}>
          <thead><tr><th>{t("Application")}</th><th className="num">{t("Processeur")}</th><th className="num">RAM</th><th className="num">{t("Carte graphique")}</th></tr></thead>
          <tbody>
            {rows.map((r) => (
              <tr key={r.key}>
                <td className="grow"><div className="row"><AppLogo small name={nameOf(r.key)} icon={r.key[0] === "w" ? info(r.key.slice(2))?.icon : undefined} /><span className="name ellipsis">{nameOf(r.key)}</span></div></td>
                {cell(r.cpu, "cpu", "m1")}{cell(r.mem, "mem", "m2")}{cell(r.gpu, "gpu", "m3")}
              </tr>
            ))}
          </tbody>
        </table>
      ) : <div className="skeleton" style={{ height: 300, margin: 18 }} />}
    </Card>
  );
}

export default function Overview() {
  const t = useT();
  const snap = useSnap();
  const go = useNav();
  const nameOf = useNameOf();
  const { info } = useApps();
  const { settings } = useSettings();
  const { items, reload } = useCandidates();

  const w = snap?.windows?.mem;
  const vm = snap?.wsl.vm;
  const cpu = snap?.windows?.cpu;
  const gpu = mainGpu(snap?.windows?.gpus);
  const io = snap?.windows?.io;
  const groups = snap?.windows?.groups ?? [];
  const running = (snap?.docker?.engines ?? []).flatMap((e) => (e.containers ?? []).filter((c) => c.state === "running"));
  const diskGain = (items ?? []).filter((c) => c.resource === "disk").reduce((a, c) => a + c.gain, 0);
  const vols = snap?.storage?.volumes ?? [];
  const volTotal = vols.reduce((a, v) => a + v.total, 0);
  const volFree = vols.reduce((a, v) => a + v.free, 0);
  const full = pct(volTotal - volFree, volTotal);
  const app = (name: string | undefined, amount: string): [ReactNode, ReactNode, ReactNode] | undefined => (name ? [<AppLogo small name={nameOf(`w:${name}`)} icon={info(name)?.icon} />, nameOf(`w:${name}`), amount] : undefined);
  const best = (of: (g: (typeof groups)[number]) => number) => groups.filter((g) => !g.protected).reduce<(typeof groups)[number] | undefined>((a, g) => (of(g) > (a ? of(a) : 0) ? g : a), undefined);
  const topCpu = best((g) => g.cpu), topMem = best((g) => g.mem), topGpu = gpu?.procs[0]?.[1] ? gpu.procs[0] : undefined;
  const degrees = (v: number) => `${Math.round(v)} °C`;
  const spark = <T extends { ts: number }>(label: string, l: T[], of: (p: T) => number, top?: number, levels?: [number, number]) => {
    const v = l.map(of);
    return v.length > 1 && <Spark ts={l.map((p) => p.ts)} values={v} max={top ?? Math.max(1, ...v)} levels={levels} label={label} />;
  };
  const low = settings.alerts.disk_free_pct;
  const alerts: { page: Page; icon: ReactNode; text: string }[] = [
    ...(w && pct(w.used, w.total) >= 90 ? [{ page: "memory" as Page, icon: <MemoryStick size={13} />, text: t("RAM presque pleine") }] : []),
    ...(cpu?.temp != null && cpu.temp >= 90 ? [{ page: "cpu" as Page, icon: <Thermometer size={13} />, text: `${t("Processeur")} : ${degrees(cpu.temp)}` }] : []),
    ...(gpu?.temp != null && gpu.temp >= 90 ? [{ page: "gpu" as Page, icon: <Thermometer size={13} />, text: `${t("Carte graphique")} : ${degrees(gpu.temp)}` }] : []),
    ...(snap?.windows?.hogs ?? []).map((h) => ({ page: "cpu" as Page, icon: <Cpu size={13} />, text: t("{name} occupe le processeur en arrière-plan ({pct})", { name: nameOf(`w:${h.name}`), pct: percent(h.cpu) }) })),
    ...vols.filter((v) => !v.removable && pct(v.free, v.total) < low).map((v) => ({ page: "storage" as Page, icon: <HardDrive size={13} />, text: t("{disk} presque plein : {free} libres", { disk: v.mount, free: bytes(v.free) }) })),
  ];

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Vue d'ensemble")}</h1>
          <p>{cpu ? `${t("{n} processus", { n: groups.reduce((a, g) => a + g.count, 0) })} · ${t("PC allumé depuis {t}", { t: duration(cpu.uptime) })}` : t("Collecte en cours…")}</p>
        </div>
        {snap && <div className="actions wrap">
          {alerts.length ? alerts.map((a) => <button key={a.text} className="chip alert" onClick={() => go(a.page)}>{a.icon}{a.text}</button>)
            : <span className="badge good"><Check size={13} />{t("Rien à signaler")}</span>}
          {alerts.length > 0 && <AskAi q={`${t("Atlas signale ceci. Explique-moi et propose quoi faire :")} ${alerts.map((a) => a.text).join(" ; ")}`} />}
        </div>}
      </div>

      <div className="grid g4">
        <Dial label={t("Processeur")} icon={<Cpu size={17} />} value={cpu?.total} temp={cpu?.temp} onClick={() => go("cpu")} chart={spark(t("Processeur"), cpuTrail, (p) => p.total, 100, [50, 80])}
          sub={cpu && `${decimal((cpu.total / 100) * cpu.cores.length)} ${t("threads occupés sur {n}", { n: cpu.cores.length })}`} foot={topCpu && app(topCpu.name, percent(topCpu.cpu))} />
        <Dial label={t("Mémoire")} icon={<MemoryStick size={17} />} value={w && pct(w.used, w.total)} onClick={() => go("memory")} chart={spark(t("Mémoire"), memTrail, (p) => pct(p.win_used, p.win_total), 100, [50, 80])}
          sub={w && t("{a} utilisés sur {b}", { a: bytes(w.used), b: bytes(w.total) })} foot={topMem && app(topMem.name, bytes(topMem.mem))} />
        <Dial label={t("Carte graphique")} icon={<GpuIcon size={17} />} value={gpu?.util} temp={gpu?.temp} onClick={() => go("gpu")} chart={spark(t("Carte graphique"), gpuTrail, (p) => p.gpus.find((g) => g.name === gpu?.name)?.util ?? 0, 100, [50, 80])}
          sub={gpu && t("{a} de mémoire sur {b}", { a: bytes(gpu.used), b: bytes(gpu.total) })} foot={topGpu && app(topGpu[0], percent(topGpu[1]))} />
        <Dial label={t("Stockage")} icon={<HardDrive size={17} />} value={vols.length ? full : undefined} onClick={() => go("storage")} sub={vols.length > 0 && `${bytes(volFree)} ${t("libres")}`}
          chart={<div className="dial-disks">{vols.slice(0, 5).map((v) => { const p = pct(v.total - v.free, v.total); return <span key={v.mount} title={`${v.mount} ${Math.round(p)} %`}><i><i style={{ height: `${p}%`, background: `var(--${level(p)})` }} /></i>{v.mount.replace(/\\$/, "")}</span>; })}</div>}
          foot={items ? [<span className="dial-ic sm"><Trash2 size={15} /></span>, t("À récupérer"), bytes(diskGain)] : undefined} />
      </div>

      <div className="grid g4 mt">
        <Stat label={t("Réseau")} icon={<Wifi size={15} />} text={io ? rate(io.down) : ["—", ""]} back={spark(t("Réseau"), ioTrail, (p) => p.down + p.up, Math.max(2 ** 17, ...ioTrail.map((p) => p.down + p.up)))}
          hint={io ? t("reçus · {up} envoyés", { up: rateText(io.up) }) : "—"} />
        <Stat tone={level(io?.busy ?? 0)} label={t("Activité des disques")} icon={<HardDrive size={15} />} text={io ? [percent(io.busy).slice(0, -2), "%"] : ["—", ""]} back={spark(t("Activité des disques"), ioTrail, (p) => p.busy, 100, [50, 80])}
          hint={io ? t("lit {r} · écrit {w}", { r: rateText(io.read), w: rateText(io.write) }) : "—"} />
        <Stat label={t("WSL et Docker")} icon={<Terminal size={15} />} value={vm ? w?.vmmem : undefined} onClick={() => go(running.length ? "docker" : "memory")} back={vm && spark(t("WSL et Docker"), memTrail, (p) => p.wsl_real + p.wsl_cache)}
          hint={vm ? t("{n} conteneur(s) en cours", { n: running.length }) : t("WSL arrêté")} />
        <FreeRamTile onDone={reload} />
      </div>

      <div className="stack mt">
        <Activity card={gpu?.name} />
        <TopPrograms />
        <Card title={t("À nettoyer en priorité")} icon={<Trash2 size={16} />} right={<button className="btn ghost sm" onClick={() => go("candidates")}>{t("Tout voir")}<ArrowRight size={14} /></button>}>
          {items && items.length === 0 && <Empty icon={<Sparkles size={24} />} title={t("Rien à signaler")}>{t("Aucun candidat pour l'instant.")}</Empty>}
          {!items && <div className="skeleton" style={{ height: 120 }} />}
          <div className="list">{(items ?? []).slice(0, 4).map((c) => <CandidateRow key={c.id} c={c} onDone={reload} />)}</div>
        </Card>
      </div>
    </div>
  );
}
