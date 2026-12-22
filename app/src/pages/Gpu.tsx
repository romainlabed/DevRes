import { ReactNode, useMemo, useState } from "react";
import { Flame, Gauge, Gpu as GpuIcon, MemoryStick, Thermometer, Zap } from "lucide-react";
import { bytes, call, decimal, Gpu, GpuPoint, gpuTrail, percent } from "../api";
import { useSettings, useSnap } from "../App";
import { AppLogo, useApps } from "../applist";
import { AskAi } from "../AiPanel";
import { useT } from "../i18n";
import { HistoryChart, Spark } from "../memchart";
import { Card, Empty, heat, level, Meter, Seg, Stat } from "../ui";
import { average, bandSeries, bandsOf, MiniGrid, RestDialog, unnamed, UseMap } from "../usage";
import { useMemActions, useWhen } from "./Memory";

type By = "util" | "mem";
/** One card at one moment, `total` and `procs` in the unit shown on the big chart. */
type View = { ts: number; gpu?: Gpu; total: number; procs: Record<string, number> };

const ENGINES: Record<string, string> = {
  "3D": "3D", Compute: "Calcul", Cuda: "CUDA", Copy: "Copie", VideoDecode: "Décodage vidéo", VideoEncode: "Encodage vidéo", VideoProcessing: "Traitement vidéo",
};
const short = (name: string) => name.replace(/\((R|TM)\)/g, "").replace(/^(NVIDIA|AMD|Intel) (GeForce |Radeon )?/, "").replace(/ (Laptop GPU|Graphics)/, "");
const parts = (s: string): [string, string] => { const i = s.lastIndexOf(" "); return [s.slice(0, i), s.slice(i + 1)]; };

function Page({ sub, right, children }: { sub?: string; right?: ReactNode; children: ReactNode }) {
  const t = useT();
  return (
    <div className="page">
      <div className="page-head"><div><h1>{t("Carte graphique")}</h1>{sub && <p>{sub}</p>}</div><div className="actions">{right}<AskAi q={t("Ma carte graphique : qu'est-ce qui l'utilise, et y a-t-il quelque chose à corriger ?")} /></div></div>
      {children}
    </div>
  );
}

/** The real card first, not the one inside the processor. */
export const mainGpu = (l?: Gpu[] | null): Gpu | undefined => [...(l ?? [])].sort((a, b) => +a.integrated - +b.integrated)[0];

export default function GpuPage() {
  const t = useT();
  const snap = useSnap();
  const when = useWhen();
  const { info } = useApps();
  const action = useMemActions();
  const pct = useSettings().settings.cpu.chart_pct;
  const [card, setCard] = useState<string | null>(null);
  const [by, setBy] = useState<By>("util");
  const [picked, setPicked] = useState<{ ts: number; span: number } | null>(null);
  const [hist, setHist] = useState<GpuPoint[] | null>(null); // null = live
  const [rest, setRest] = useState(false);

  const gpus = snap?.windows?.gpus ?? [];
  const now = gpus.find((g) => g.name === card) ?? mainGpu(gpus);
  const name = now?.name;
  const live = useMemo(() => [...gpuTrail], [picked ?? snap]); // stands still on the moment clicked
  const raw = hist ?? live;
  const at = useMemo(() => {
    const seen = new WeakMap<GpuPoint, View>();
    return (p: GpuPoint) => {
      let v = seen.get(p);
      if (!v) {
        const gpu = p.gpus?.find((g) => g.name === name);
        v = { ts: p.ts, gpu, total: (by === "util" ? gpu?.util : gpu?.used) ?? 0, procs: Object.fromEntries((gpu?.procs ?? []).map(([n, u, m]) => [`w:${n}`, by === "util" ? u : m])) };
        seen.set(p, v);
      }
      return v;
    };
  }, [name, by]);
  const points = useMemo(() => raw.map(at), [raw, at]);
  const nameOf = (k: string) => info(k.slice(2))?.name ?? k.slice(2);
  const fmt = by === "util" ? percent : (v: number) => bytes(v);
  const max = by === "util" ? 100 : now?.total ?? 1;
  const bands = useMemo(() => bandsOf(points, () => true, (pct * max) / 100), [points, pct, max]);
  const series = bandSeries(bands, at, t("Tout le reste"), nameOf);

  // the moment clicked, the last 20 s when live, else the whole period
  const near = picked && points.length ? points.reduce((a, p) => (Math.abs(p.ts - picked.ts) < Math.abs(a.ts - picked.ts) ? p : a)) : undefined;
  const g = near ? near.gpu : now;
  const span = near ? [near] : hist ? points : points.filter((p) => p.ts > points[points.length - 1].ts - 20);
  const period = near ? when(near.ts) : hist ? t("moyenne de la période affichée") : t("moyenne des 20 dernières secondes");
  const others = average(unnamed(span, bands));
  const restTotal = span.length ? span.reduce((a, p) => a + Math.max(0, p.total - bands.reduce((b, x) => b + (x.on.has(p) ? p.procs[x.key] ?? 0 : 0), 0)), 0) / span.length : 0;
  const ts = points.map((p) => p.ts);
  const memory = useMemo(() => average(span.map((p) => ({ procs: Object.fromEntries((p.gpu?.procs ?? []).map(([n, , m]) => [`w:${n}`, m])) }))).filter(([, v]) => v > 0), [near, points]);

  if (snap && !snap.modules.ram_windows) return <Page><Card><Empty icon={<GpuIcon size={24} />} title={t("Le module Windows est désactivé dans les Paramètres.")} /></Card></Page>;
  if (snap?.windows?.gpus && !now) return <Page><Card><Empty icon={<GpuIcon size={24} />} title={t("Aucune carte graphique détectée")} /></Card></Page>;

  const spark = (label: string, of: (x: Gpu) => number | null, top: number, levels?: [number, number]) => {
    const v = points.filter((p) => p.gpu && of(p.gpu) != null);
    return v.length > 1 && <Spark ts={v.map((p) => p.ts)} values={v.map((p) => of(p.gpu!)!)} max={top} levels={levels} label={label} />;
  };
  const temps = points.flatMap((p) => p.gpu?.temp ?? []);
  const watts = points.flatMap((p) => p.gpu?.power ?? []);
  const none = t("cette carte ne la donne pas");
  const top = now?.procs[0]?.[1] ? now.procs[0] : undefined;
  const engine = (k: string) => (ENGINES[k] ? t(ENGINES[k]) : k);
  const busiest = now && Object.entries(now.engines).sort((a, b) => b[1] - a[1])[0];
  // the usual engines, and the others once they worked
  const engines = Object.keys(now?.engines ?? {}).filter((k) => (k in ENGINES) || points.some((p) => (p.gpu?.engines[k] ?? 0) >= 1))
    .sort((a, b) => (Object.keys(ENGINES).indexOf(a) + 1 || 99) - (Object.keys(ENGINES).indexOf(b) + 1 || 99));
  const groups = new Map((snap?.windows?.groups ?? []).map((x) => [x.name.toLowerCase(), x]));
  const topMem = Math.max(1, ...(g?.procs ?? []).map((p) => p[2]));
  const video = now?.integrated ? t("RAM empruntée") : t("Mémoire vidéo");

  return (
    <Page sub={now ? [now.name, now.integrated ? t("intégrée au processeur, elle emprunte la RAM du PC") : t("{mem} de mémoire dédiée", { mem: bytes(now.total) })].join(" · ") : t("Collecte en cours…")}
      right={gpus.length > 1 && gpus.map((x) => (
        <button key={x.name} className={`chip ${x.name === name ? "on" : "dim"}`} aria-pressed={x.name === name} title={x.name} onClick={() => setCard(x.name)}><GpuIcon size={13} />{short(x.name)}<b>{percent(x.util)}</b></button>
      ))}>
      <div className="grid g5">
        <Stat tone={level(now?.util ?? 0)} label={t("Utilisation")} icon={<Gauge size={15} />} text={now ? parts(percent(now.util)) : ["—", ""]} back={spark(t("Utilisation"), (x) => x.util, 100, [50, 80])}
          hint={busiest && busiest[1] >= 0.1 ? t("surtout {engine}", { engine: engine(busiest[0]) }) : t("au repos")} />
        <Stat tone={heat(now?.temp ?? 0)} label={t("Température")} icon={<Thermometer size={15} />} text={now?.temp != null ? [String(Math.round(now.temp)), "°C"] : ["—", ""]} back={spark(t("Température"), (x) => x.temp, 120, [70, 90])}
          hint={now?.temp == null ? none : [temps.length > 1 && t("de {a} à {b} °C sur la période", { a: Math.round(Math.min(...temps)), b: Math.round(Math.max(...temps)) }), now.fan && `${now.fan} ${t("tr/min")}`].filter(Boolean).join(" · ")} />
        <Stat tone={level(now ? (now.used / Math.max(1, now.total)) * 100 : 0)} label={video} icon={<MemoryStick size={15} />} value={now?.used} back={spark(video, (x) => x.used, now?.total ?? 1, now && [now.total * 0.5, now.total * 0.8])}
          hint={now ? t("{pct} de {total}", { pct: percent((now.used / Math.max(1, now.total)) * 100), total: bytes(now.total) }) : "—"} />
        <Stat label={t("Consommation")} icon={<Zap size={15} />} text={now?.power != null ? [decimal(now.power), "W"] : ["—", ""]} back={spark(t("Consommation"), (x) => x.power, Math.max(20, ...watts))}
          hint={now?.clock != null ? t("puce à {mhz} MHz", { mhz: now.clock }) : none} />
        <Stat label={t("App la plus gourmande")} icon={<Flame size={15} />} text={top ? parts(percent(top[1])) : ["—", ""]} hint={top ? nameOf(`w:${top[0]}`) : t("au repos")}
          back={top && spark(top[0], (x) => x.procs.find((p) => p[0] === top[0])?.[1] ?? 0, Math.max(5, ...points.map((p) => p.gpu?.procs.find((x) => x[0] === top[0])?.[1] ?? 0)))} />
      </div>

      <div className="stack mt">
        <HistoryChart title={t("Qui utilise la carte graphique")} max={max} fmt={by === "util" ? percent : (v) => bytes(v, 1)} height="clamp(260px, 38vh, 460px)" series={series}
          right={<Seg value={by} onChange={setBy} options={[["util", t("Utilisation")], ["mem", t("Mémoire")]]} />}
          live={live} load={(secs, to) => call<GpuPoint[]>("gpu_history", { secs, to })} onData={setHist}
          note={(p) => { const x = p && at(p).gpu; return x?.temp != null ? ` · ${Math.round(x.temp)} °C` : ""; }} clickable="rest" onSerie={() => setRest(true)}
          picked={picked?.ts} onPick={(ts, span) => setPicked(ts == null ? null : { ts, span })} />

        {rest && <RestDialog list={others} total={restTotal} when={period} nameOf={nameOf} fmt={fmt} onClose={() => setRest(false)}
          note={t("{n} programmes sous {min} % de la carte (seuil réglable dans les Paramètres)", { n: others.filter(([, v]) => v > 0).length, min: pct })} leftNote={t("réservé par Windows et le pilote, ou programmes déjà fermés")} />}

        <MiniGrid row title={t("Moteurs")} icon={<GpuIcon size={16} />} sub={near ? t("à l'instant choisi") : t("les parties de la carte, chacune avec son travail")} ts={ts} picked={picked?.ts}
          items={engines.map((k) => ({ name: engine(k), value: g?.engines[k] ?? 0, values: points.map((p) => p.gpu?.engines[k] ?? 0) }))} />

        <UseMap list={memory} root={video} unit={t("mémoire de la carte graphique")} small={2 ** 22} fmt={(v) => bytes(v)} title={`${now?.integrated ? t("Carte de la RAM empruntée") : t("Carte de la mémoire vidéo")} · ${period}`}
          sub={(v) => t("{mem} utilisés par des programmes", { mem: bytes(v) })} past={!!near} live={!near && !hist} nameOf={nameOf} />

        <Card flush title={near ? t("Programmes · {time}", { time: when(near.ts) }) : t("Programmes")} icon={<GpuIcon size={16} />} sub={t("sur {card}", { card: short(name ?? "") })}>
          <table className="table" style={{ marginTop: 12 }}>
            <thead><tr><th>{t("Application")}</th><th>{t("Moteur")}</th><th>{t("Activité")}</th><th className="num">{t("Utilisation")}</th><th className="num">{video}</th><th /></tr></thead>
            <tbody>
              {(g?.procs ?? []).map(([n, u, m, e]) => {
                const v = points.map((p) => p.gpu?.procs.find((x) => x[0] === n)?.[1] ?? 0);
                const own = groups.get(n.toLowerCase());
                return (
                  <tr key={n}>
                    <td><span className="row" style={{ gap: 8 }}><AppLogo small name={nameOf(`w:${n}`)} icon={info(n)?.icon} /><span className="name ellipsis" style={{ maxWidth: 320 }} title={n}>{nameOf(`w:${n}`)}</span></span></td>
                    <td className="muted">{u >= 0.05 ? engine(e) : ""}</td>
                    <td><Spark ts={ts} values={v} max={Math.max(5, ...v)} mark={picked?.ts} label={n} /></td>
                    <td className="num muted">{percent(u)}</td>
                    <td className="num">{m > 0 && <div className="cell-bar"><Meter thin total={topMem} parts={[[m, "m1"]]} /><span>{bytes(m)}</span></div>}</td>
                    <td className="acts">{!near && own && action({ k: "win", name: own.name, protected: own.protected }, true)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
          {!g?.procs.length && <Empty icon={<GpuIcon size={24} />} title={near && !g ? t("Pas de détail pour cet instant") : t("Aucun programme n'utilise cette carte")} />}
        </Card>
      </div>
    </Page>
  );
}
