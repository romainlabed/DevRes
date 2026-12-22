// Activity of the PC on the Overview: processor, memory and graphics card over time.
import { ReactNode, useMemo, useState } from "react";
import { Area, AreaChart, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Cpu, Gpu as GpuIcon, MemoryStick } from "lucide-react";
import { call, cpuTrail, GpuPoint, gpuTrail, memTrail, pct, percent, Sample } from "./api";
import { useSnap } from "./App";
import { useT } from "./i18n";
import { HistoryChart } from "./memchart";
import { level, Seg } from "./ui";

type Act = { ts: number; cpu: number; ram: number; gpu: number };
type Key = "cpu" | "ram" | "gpu";
type Line = { key: Key; name: string; icon: ReactNode; color: string };

/** The three over the `secs` before `to`. The card is recorded less often: nearest record, else a gap (NaN). */
async function activity(secs: number, to: number | null, card?: string): Promise<Act[]> {
  const [mem, gpu] = await Promise.all([call<Sample[]>("history", { secs, to }), call<GpuPoint[]>("gpu_history", { secs, to })]);
  const step = Math.max(1, Math.floor(secs / 300));
  let i = 0;
  return mem.map((s) => {
    while (i + 1 < gpu.length && Math.abs(gpu[i + 1].ts - s.ts) <= Math.abs(gpu[i].ts - s.ts)) i++;
    const g = gpu[i] && Math.abs(gpu[i].ts - s.ts) <= step + 60 ? gpu[i].gpus?.find((x) => x.name === card) : undefined;
    return { ts: s.ts, cpu: s.cpu ?? NaN, ram: pct(s.win_used, s.win_total), gpu: g?.util ?? NaN };
  });
}

const last = (d: Act[], k: Key) => { for (let i = d.length - 1; i >= 0; i--) if (!isNaN(d[i][k])) return d[i][k]; return NaN; };
const show = (v: number) => (isNaN(v) ? "—" : percent(v));

/** One track per part, the same moment under the mouse on the three. */
function Lanes({ data, lines, time }: { data: Act[]; lines: Line[]; time: (ts: number) => string }) {
  const rows = data.map((p) => ({ ts: p.ts, cpu: isNaN(p.cpu) ? null : p.cpu, ram: isNaN(p.ram) ? null : p.ram, gpu: isNaN(p.gpu) ? null : p.gpu }));
  return (
    <div className="lanes">
      {lines.map((l, i) => (
        <div className="lane-row" key={l.key} style={{ ["--lv" as string]: l.color }}>
          <div className="lane-name"><span className="dial-ic">{l.icon}</span><span>{l.name}<b>{show(last(data, l.key))}</b></span></div>
          <div className="lane-plot" style={{ height: i === lines.length - 1 ? 106 : 80 }}>
            <ResponsiveContainer>
              <AreaChart data={rows} syncId="activity" syncMethod="value" margin={{ top: 6, right: 4, left: 4, bottom: 0 }}>
                <defs><linearGradient id={`lane-${l.key}`} x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor={l.color} stopOpacity={0.5} /><stop offset="1" stopColor={l.color} stopOpacity={0.03} /></linearGradient></defs>
                <XAxis dataKey="ts" type="number" scale="time" domain={["dataMin", "dataMax"]} hide={i !== lines.length - 1} height={26} tickCount={8} tickFormatter={time} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={60} />
                <YAxis domain={[0, 100]} hide />
                <ReferenceLine y={50} stroke="var(--grid)" strokeDasharray="3 4" />
                <Tooltip cursor={{ stroke: "var(--border-strong)" }} isAnimationActive={false}
                  content={({ active, payload, label }: any) => active && payload?.[0]?.value != null ? <div className="lane-tip"><b>{percent(payload[0].value)}</b>{i === 0 && <span>{time(Number(label))}</span>}</div> : null} />
                <Area type="monotone" dataKey={l.key} stroke={l.color} strokeWidth={2.5} fill={`url(#lane-${l.key})`} connectNulls isAnimationActive={false} />
              </AreaChart>
            </ResponsiveContainer>
          </div>
        </div>
      ))}
    </div>
  );
}

const BARS = 90;
/** Value of each bar: average of its points, or between its neighbours when they are close. NaN: nothing was measured. */
function bars(data: Act[], k: Key): number[] {
  const pts = data.filter((p) => !isNaN(p[k])), from = data[0].ts, span = Math.max(1, data[data.length - 1].ts - from), width = span / BARS;
  let i = 0;
  return Array.from({ length: BARS }, (_, b) => {
    const start = from + b * width, end = start + width, mid = start + width / 2;
    while (i < pts.length && pts[i].ts < start) i++;
    let n = i, sum = 0;
    for (; n < pts.length && (pts[n].ts < end || b === BARS - 1); n++) sum += pts[n][k];
    if (n > i) return sum / (n - i);
    const a = pts[i - 1], c = pts[i];
    return a && c && c.ts - a.ts <= 20 + span / 100 ? a[k] + ((c[k] - a[k]) * (mid - a.ts)) / (c.ts - a.ts) : NaN;
  });
}

/** Thin bars: the height is the value, the colour its level. */
function Heat({ data, lines, time }: { data: Act[]; lines: Line[]; time: (ts: number) => string }) {
  const from = data[0].ts, span = data[data.length - 1].ts - from;
  const [at, setAt] = useState<number | null>(null); // bar under the mouse, on the three rows
  return (
    <div className="heat" onMouseLeave={() => setAt(null)}>
      {lines.map((l) => {
        const v = bars(data, l.key), now = at == null ? last(data, l.key) : v[at];
        return (
          <div className="heat-row" key={l.key}>
            <div className="lane-name" style={{ ["--lv" as string]: `var(--${level(now)})` }}><span className="dial-ic">{l.icon}</span><span>{l.name}<b>{show(now)}</b></span></div>
            <div className="heat-bars" role="img" aria-label={`${l.name} ${show(now)}`}>
              {v.map((x, i) => <span key={i} className={i === at ? "on" : ""} onMouseEnter={() => setAt(i)}><i style={isNaN(x) ? { height: 4 } : { height: `max(6px, ${x}%)`, ["--lv" as string]: `var(--${level(x)})` }} /></span>)}
            </div>
          </div>
        );
      })}
      <div className="heat-axis">{at == null ? <><span>{time(from)}</span><span>{time(from + span / 2)}</span><span>{time(from + span)}</span></> : <b style={{ marginLeft: `calc(${((at + 0.5) / BARS) * 100}% - 30px)` }}>{time(from + ((at + 0.5) * span) / BARS)}</b>}</div>
    </div>
  );
}

type Look = "lanes" | "lines" | "heat";
const LOOK = "devres.activity";

export function Activity({ card }: { /** name of the graphics card shown */ card?: string }) {
  const t = useT();
  const snap = useSnap();
  const [look, setLook] = useState<Look>(() => (localStorage.getItem(LOOK) as Look) || "lines");
  const live = useMemo(() => {
    const ram = new Map(memTrail.map((p) => [p.ts, pct(p.win_used, p.win_total)])), gpu = new Map(gpuTrail.map((p) => [p.ts, p.gpus.find((g) => g.name === card)?.util]));
    return cpuTrail.map((p): Act => ({ ts: p.ts, cpu: p.total, ram: ram.get(p.ts) ?? NaN, gpu: gpu.get(p.ts) ?? NaN }));
  }, [snap, card]);
  const lines: Line[] = [
    { key: "cpu", name: t("Processeur"), icon: <Cpu size={17} />, color: "var(--c-cpu)" },
    { key: "ram", name: t("Mémoire"), icon: <MemoryStick size={17} />, color: "var(--c-ram)" },
    { key: "gpu", name: t("Carte graphique"), icon: <GpuIcon size={17} />, color: "var(--c-gpu)" },
  ];
  // 0 is drawn on the axis, a missing measure leaves a gap
  const line = (v: number) => (isNaN(v) ? 0 : Math.max(1e-6, v));
  const View = look === "lanes" ? Lanes : Heat;
  return (
    <HistoryChart<Act> title={t("Activité du PC")} height="clamp(280px, 38vh, 420px)" max={100} overlay fmt={percent} live={live} load={(secs, to) => activity(secs, to, card)}
      right={<Seg value={look} onChange={(v) => { setLook(v); localStorage.setItem(LOOK, v); }} options={[["lines", t("Courbes")], ["lanes", t("Pistes")], ["heat", t("Chaleur")]]} />}
      view={look === "lines" ? undefined : (data, time) => <View data={data} lines={lines} time={time} />}
      series={lines.map((l) => ({ key: l.key, name: l.name, color: l.color, get: (p) => line(p[l.key]) }))} />
  );
}
