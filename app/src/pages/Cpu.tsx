import { ReactNode, useMemo, useState } from "react";
import { Check, Container, Cpu, EyeOff, Flame, Gauge, Monitor, ShieldCheck, Terminal, Thermometer, Turtle, Wrench } from "lucide-react";
import { bytes, call, CpuPoint, cpuTrail, decimal, duration, percent } from "../api";
import { useNav, useSettings, useSnap } from "../App";
import { AskAi } from "../AiPanel";
import { useT } from "../i18n";
import { Card, Empty, heat, level, Stat } from "../ui";
import { AppList, AppLogo, useApps } from "../applist";
import { HistoryChart, Spark } from "../memchart";
import { average, bandSeries, bandsOf, MiniGrid, RestDialog, unnamed, UseMap, useNameOf } from "../usage";
import { PastProcesses, ProcessTable, Row, Show, useMemActions, usePast, useProcRows, useWhen } from "./Memory";

const parts = (v: number): [string, string] => [percent(v).slice(0, -2), "%"];

/** Apps without a window that stay busy (thresholds in Settings > General). */
function Hogs() {
  const t = useT();
  const hogs = useSnap()?.windows?.hogs ?? [];
  const { settings: s, update } = useSettings();
  const { info } = useApps();
  const action = useMemActions();
  if (!hogs.length) return null;
  return (
    <Card title={t("Occupent le processeur sans fenêtre")} icon={<Flame size={16} />}>
      <div className="muted" style={{ fontSize: 13, marginBottom: 8 }}>{t("Ces apps tournent en arrière-plan et consomment du processeur. À vous de juger si c'est utile.")}</div>
      <div className="list">
        {hogs.map((h) => (
          <div className="li" key={h.name}>
            <AppLogo small name={info(h.name)?.name ?? h.name} icon={info(h.name)?.icon} />
            <span className="name">{info(h.name)?.name ?? h.name}</span>
            <span className="grow muted">{t("{cpu} en moyenne depuis {time}", { cpu: percent(h.cpu), time: duration(h.secs) })} · {bytes(h.mem)}</span>
            {action({ k: "win", name: h.name, protected: false }, true)}
            <button className="btn sm" onClick={() => update({ cpu: { ...s.cpu, hog_ignored: [...s.cpu.hog_ignored, h.name.toLowerCase()] } })}><EyeOff size={14} />{t("Ne plus signaler")}</button>
          </div>
        ))}
      </div>
    </Card>
  );
}

// what a build starts; children follow (cargo → rustc → link)
const BUILD = ["cargo", "msbuild", "cl", "link", "cmake", "ninja", "dotnet", "unity"];

/** The two priority lists; an app is in one at most. */
function usePriority() {
  const { settings: s, update } = useSettings();
  const set = (k: "protect" | "slow", v: string[]) => {
    const other = k === "protect" ? "slow" : "protect";
    return update({ cpu: { ...s.cpu, [k]: v, [other]: s.cpu[other].filter((n) => !v.includes(n)) } });
  };
  return { cpu: s.cpu, set };
}

/** Apps that go first, and apps that give way when the CPU is saturated (priority.rs). */
function PriorityCard() {
  const t = useT();
  const go = useNav();
  const snap = useSnap();
  const st = snap?.windows?.priority;
  const { cpu, set } = usePriority();
  const build = BUILD.filter((n) => !cpu.slow.includes(n) && !cpu.protect.includes(n));
  return (
    <Card title={t("Priorités")} icon={<ShieldCheck size={16} />} sub={t("réglables aussi depuis la liste des processus")} right={st?.slowing ? <span className="badge warn">{t("Processeur saturé : apps freinées")}</span> : undefined}>
      <div className="grid g2">
        <div className="lane">
          <div className="lane-head"><span className="icon-chip"><ShieldCheck size={16} /></span><div><b>{t("Toujours en premier")}</b><small>{t("Passent avant les autres quand le processeur manque, par exemple Discord pendant un appel.")}</small></div></div>
          <AppList title={t("Toujours en premier")} names={cpu.protect} onChange={(v) => set("protect", v)} />
        </div>
        <div className="lane">
          <div className="lane-head"><span className="icon-chip"><Turtle size={16} /></span><div><b>{t("Freinées quand le processeur sature")}</b><small>{t("Au-dessus de 85 % pendant 10 s, elles et ce qu'elles lancent cèdent la place, puis reprennent.")}</small></div></div>
          <AppList title={t("Freinées quand le processeur sature")} names={cpu.slow} onChange={(v) => set("slow", v)}>
            {build.length > 0 && <button type="button" className="btn sm ghost" onClick={() => set("slow", [...cpu.slow, ...build])}><Wrench size={14} />{t("Outils de compilation")}</button>}
          </AppList>
        </div>
      </div>
      {!!st?.denied.length && <div className="note warn mt">{t("Windows refuse de changer la priorité de : {names}", { names: st.denied.join(", ") })}</div>}
      {snap?.wsl.installed && <div className="note mt"><span className="grow">{t("WSL et Docker ne peuvent pas être freinés de cette façon. Pour garder de la place, limitez leur nombre de processeurs.")}</span><button className="btn sm" onClick={() => go("wsl")}>{t("Réglages WSL")}</button></div>}
    </Card>
  );
}

/** Shield and turtle of a process row: one click puts the app in a priority list, or takes it out. */
function PriorityButtons({ name }: { name: string }) {
  const t = useT();
  const { cpu, set } = usePriority();
  const n = name.toLowerCase();
  const one = (k: "protect" | "slow", icon: ReactNode, label: string) => {
    const on = cpu[k].includes(n);
    return <button type="button" className={`prio ${k} ${on ? "on" : ""}`} aria-pressed={on} aria-label={`${label} : ${name}`} title={label} onClick={(e) => { e.stopPropagation(); set(k, on ? cpu[k].filter((x) => x !== n) : [...cpu[k], n]); }}>{icon}</button>;
  };
  return <span className="row" style={{ gap: 4, justifyContent: "center" }}>{one("protect", <ShieldCheck size={15} />, t("Toujours en premier"))}{one("slow", <Turtle size={15} />, t("Freinée quand le processeur sature"))}</span>;
}

const shownIn = (show: Show, k: string) => (k[0] === "w" ? show.win : k[0] === "c" ? show.docker : show.wsl);

export default function CpuPage() {
  const t = useT();
  const snap = useSnap();
  const { info } = useApps();
  const [show, setShow] = useState<Show>({ win: true, wsl: true, docker: true });
  const [picked, setPicked] = useState<{ ts: number; span: number } | null>(null);
  const [hist, setHist] = useState<CpuPoint[] | null>(null); // null = live
  const past = usePast(picked);
  const { w, vm, groups, containers, rows } = useProcRows(show);
  const cpu = snap?.windows?.cpu;
  const busiest = groups.length ? groups.reduce((a, g) => (g.cpu > a.cpu ? g : a)) : undefined;
  const docker = containers.reduce((a, c) => a + (c.cpu_pct ?? 0), 0);
  const n = cpu?.cores.length ?? 0;
  const live = useMemo(() => [...cpuTrail], [picked ?? snap]); // stands still on the moment clicked
  const points = hist ?? live;
  const [rest, setRest] = useState(false);
  const when = useWhen();

  // programs too short-lived to be measured
  const left = cpu && w ? cpu.total - w.vmmem_cpu - groups.reduce((a, g) => a + g.cpu, 0) : 0;
  const hidden: Row | null = show.win && left >= 0.5
    ? { key: "w:…", name: t("Non attribué"), source: "Windows", icon: <Monitor size={13} />, count: null, cpu: percent(left), cpuPct: left, mem: 0, subs: [] } : null;

  const nameOf = useNameOf();
  const min = useSettings().settings.cpu.chart_pct;
  const bands = useMemo(() => bandsOf(points, (k) => shownIn(show, k), min), [points, show, min]);
  const series = bandSeries(bands, (p: CpuPoint) => p, t("Tout le reste"), nameOf);

  const toggle = (k: keyof Show, icon: ReactNode, label: string) => (
    <button key={k} className={`chip ${show[k] ? "on" : "dim"}`} aria-pressed={show[k]} onClick={() => setShow({ ...show, [k]: !show[k] })}>
      {show[k] ? <Check size={13} /> : icon}{label}
    </button>
  );
  // cores at the moment clicked, else now
  const near = picked && points.length ? points.reduce((a, p) => (Math.abs(p.ts - picked.ts) < Math.abs(a.ts - picked.ts) ? p : a)) : undefined;
  const cores = (picked ? near?.cores : cpu?.cores) ?? [];
  // map and "everything else": the moment clicked, the last 20 s when live (steadier than one reading), else the whole period
  const span = near ? [near] : hist ?? live.filter((p) => p.ts > live[live.length - 1].ts - 20);
  const all = useMemo(() => average(span), [near, hist, live]);
  const mapList = useMemo(() => all.filter(([k]) => shownIn(show, k)), [all, show]);
  // what is under the threshold at each of these moments
  const others = average(unnamed(span, bands));
  const restTotal = span.length ? span.reduce((a, p) => a + series[0].get(p), 0) / span.length : 0;
  const period = near ? when(near.ts) : hist ? t("moyenne de la période affichée") : t("moyenne des 20 dernières secondes");
  const temps = points.filter((p) => p.temp != null);
  // own scale, at least 5 % so noise stays flat
  const trend = (label: string, of: (k: string) => boolean) => {
    const v = points.map((p) => Object.entries(p.procs).reduce((a, [k, x]) => a + (of(k) ? x : 0), 0));
    return <Spark ts={points.map((p) => p.ts)} values={v} max={Math.max(5, ...v)} label={label} />;
  };
  const degrees = temps.map((p) => p.temp!);

  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Processeur")}</h1><p>{cpu ? [cpu.name, cpu.physical && t("{n} cœurs", { n: cpu.physical }), t("{n} threads", { n }), t("{n} processus", { n: groups.reduce((a, g) => a + g.count, 0) }), t("PC allumé depuis {time}", { time: duration(cpu.uptime) })].filter(Boolean).join(" · ") : t("Collecte en cours…")}</p></div>
        <div className="actions">
          {toggle("win", <Monitor size={13} />, "Windows")}
          {toggle("wsl", <Terminal size={13} />, "WSL")}
          {toggle("docker", <Container size={13} />, "Docker")}
          <AskAi q={t("Mon processeur : qu'est-ce qui le charge, et comment le soulager sans fermer mes apps ?")} />
        </div>
      </div>

      {snap && !snap.modules.ram_windows ? (
        <Card><Empty icon={<Cpu size={24} />} title={t("Le module Windows est désactivé dans les Paramètres.")} /></Card>
      ) : (<>
        <div className="grid g5">
          <Stat tone={level(cpu?.total ?? 0)} label={t("Utilisation")} icon={<Gauge size={15} />} text={cpu ? parts(cpu.total) : ["—", ""]}
            back={<Spark ts={points.map((p) => p.ts)} values={points.map((p) => p.total)} max={100} levels={[50, 80]} label={t("Utilisation")} />}
            hint={cpu ? `${decimal((cpu.total / 100) * n)} ${t("threads occupés sur {n}", { n })}` : "—"} />
          <Stat tone={heat(cpu?.temp ?? 0)} label={t("Température")} icon={<Thermometer size={15} />} text={cpu?.temp != null ? [String(Math.round(cpu.temp)), "°C"] : ["—", ""]}
            back={temps.length > 1 && <Spark ts={temps.map((p) => p.ts)} values={degrees} max={120} levels={[70, 90]} label={t("Température")} />}
            hint={cpu?.temp == null ? t("ce PC ne la donne pas à Windows") : <span title={t("Capteur thermique de la carte mère, le seul que Windows donne sans pilote : il suit le processeur, à quelques degrés près.")}>{degrees.length > 1 ? t("de {a} à {b} °C sur la période", { a: Math.round(Math.min(...degrees)), b: Math.round(Math.max(...degrees)) }) : t("capteur de la carte mère")}</span>} />
          <Stat label={t("App la plus gourmande")} icon={<Flame size={15} />} text={busiest ? parts(busiest.cpu) : ["—", ""]} back={busiest && trend(busiest.name, (k) => k === `w:${busiest.name}`)} hint={busiest ? info(busiest.name)?.name ?? busiest.name : "—"} />
          <Stat label={t("VM WSL")} icon={<Terminal size={15} />} text={vm && w ? parts(w.vmmem_cpu) : ["—", ""]} back={vm && trend(t("VM WSL"), (k) => k[0] !== "w")} hint={vm ? t("Inclut WSL et Docker") : t("WSL arrêté")} />
          <Stat label={t("Conteneurs Docker")} icon={<Container size={15} />} text={snap?.docker ? parts(docker) : ["—", ""]} back={snap?.docker && trend(t("Conteneurs Docker"), (k) => k[0] === "c")}
            hint={snap?.docker ? `${containers.length} ${t("en cours")}` : t("Docker non détecté")} />
        </div>

        <div className="stack mt">
          <Hogs />
          <HistoryChart title={t("Qui utilise le processeur")} max={100} fmt={percent} height="clamp(260px, 38vh, 460px)" series={series}
            live={live} load={(secs, to) => call<CpuPoint[]>("cpu_history", { secs, to })} onData={setHist}
            note={(p) => (p?.temp != null ? ` · ${Math.round(p.temp)} °C` : "")} clickable="rest" onSerie={() => setRest(true)}
            picked={picked?.ts} onPick={(ts, span) => setPicked(ts == null ? null : { ts, span })} />

          {rest && <RestDialog list={others} note={t("{n} programmes sous {min} % du processeur (seuil réglable dans les Paramètres)", { n: others.length, min })} leftNote={t("programmes trop brefs pour être mesurés, et machine virtuelle WSL")} total={restTotal} when={period} nameOf={nameOf} onClose={() => setRest(false)} />}

          <MiniGrid title={t("Cœurs")} icon={<Cpu size={16} />} ts={points.map((p) => p.ts)} picked={picked?.ts} sub={picked ? `${t("à l'instant choisi")}${near?.temp != null ? ` · ${Math.round(near.temp)} °C` : ""}` : t("un graphique par thread, sur la même période")}
            items={cores.map((c, i) => ({ name: t("Cœur {n}", { n: i + 1 }), value: c, values: points.map((p) => p.cores[i] ?? 0) }))} />

          <UseMap list={mapList} root={t("Processeur")} unit={t("part de tout le processeur")} sub={(v) => t("{cpu} du processeur au total", { cpu: percent(v) })} title={`${t("Carte du processeur")} · ${period}`} past={!!near} live={!near && !hist} nameOf={nameOf} />

          {picked ? <PastProcesses past={past} show={show} by="cpu" /> : (<>
            <PriorityCard />
            {rows.length ? (
              <ProcessTable rows={hidden ? [...rows, hidden] : rows} by="cpu" trail={live}
                extra={{ head: t("Priorité"), cell: (r) => (r.meta?.k === "win" && !r.meta.protected ? <PriorityButtons name={r.meta.name} /> : null) }} />
            ) : <Card><Empty icon={<Cpu size={24} />} title={t("Cochez Windows, WSL ou Docker pour afficher les processus.")} /></Card>}
          </>)}
        </div>
      </>)}
    </div>
  );
}
