// History chart shared by the Overview, Memory and CPU pages: preset ranges, and drag on the chart to zoom into any window.
import { ReactNode, useEffect, useId, useState } from "react";
import { Area, AreaChart, CartesianGrid, ReferenceArea, ReferenceLine, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { ListTree, MemoryStick, Radio, ZoomOut } from "lucide-react";
import { bytes, call, Sample } from "./api";
import { useSettings } from "./App";
import { useT } from "./i18n";
import { Card, ChartTip, Empty, Seg } from "./ui";

/** Preset ranges in seconds; samples are kept 7 days (history.rs SAMPLE_DAYS). */
export const RANGES: Record<string, number> = { "15m": 900, "1h": 3600, "6h": 6 * 3600, "24h": 86400, "7j": 7 * 86400 };

export type Serie<T = Sample> = { key: string; name: string; color: string; get: (s: T) => number };
const LIVE = 180; // seconds kept by cpuTrail

/** Mini chart without axes, `values` at the times `ts`, from 0 to `max`. `mark`: the moment chosen on the big chart. `levels`: each moment is green, orange from the first value, red from the second. */
export function Spark({ ts, values, max, mark, label, levels }: { ts: number[]; values: number[]; max: number; mark?: number; label: string; levels?: [number, number] }) {
  const id = `sp${useId().replace(/\W/g, "")}`;
  const x = (at: number) => ((at - ts[0]) / Math.max(1, ts[ts.length - 1] - ts[0])) * 100;
  const pts = values.map((v, i) => `${x(ts[i]).toFixed(2)},${(40 - (Math.min(v, max) / max) * 39).toFixed(2)}`).join(" ");
  return (
    <svg className="spark" viewBox="0 0 100 40" preserveAspectRatio="none" role="img" aria-label={label}>
      {levels && (
        <linearGradient id={id} gradientUnits="userSpaceOnUse" x1="0" x2="100" y1="0" y2="0">
          {values.map((v, i) => <stop key={i} offset={x(ts[i]) / 100} style={{ stopColor: `var(${v >= levels[1] ? "--bad" : v >= levels[0] ? "--warn" : "--good"})` }} />)}
        </linearGradient>
      )}
      {values.length > 1 && <><polygon points={`0,40 ${pts} 100,40`} style={levels && { fill: `url(#${id})` }} /><polyline points={pts} style={levels && { stroke: `url(#${id})` }} /></>}
      {mark != null && x(mark) >= 0 && x(mark) <= 100 && <line x1={x(mark)} x2={x(mark)} y1="0" y2="40" />}
    </svg>
  );
}

/** `fmt`: formats the values, bytes by default. */
/** `max`: the PC's RAM, fixed at the top of the axis so the chart reads as a share of it. */
/** `onPick`: a click selects a moment (`picked`), with the seconds one point covers; null = back to live. */
/** `load`: where the points come from, memory samples by default; `onData` receives them. */
/** `live`: points of the last minutes, which add a "live" range (`onData(null)` when it is shown). */
/** `note`: text added to the time in the tooltip; `onSerie`: makes the legend entry of `clickable`, the first series, a button; the others are listed biggest first. */
/** `overlay`: the series are drawn over each other instead of stacked. */
/** `view`: draws the points another way, `time` formatting their moment. */
export function HistoryChart<T extends { ts: number } = Sample>({ title, series, height = 260, right, max, view, overlay, picked, onPick, live, load: read, onData, note, clickable, onSerie, fmt = (v) => bytes(v, 0) }: { title: ReactNode; series: Serie<T>[]; live?: T[]; load?: (secs: number, to: number | null) => Promise<T[]>; onData?: (d: T[] | null) => void; note?: (p: T) => string; clickable?: string; onSerie?: () => void; height?: number | string; right?: ReactNode; max?: number; view?: (data: T[], time: (ts: number) => string) => ReactNode; overlay?: boolean; picked?: number | null; onPick?: (ts: number | null, span: number) => void; fmt?: (v: number) => string }) {
  const t = useT();
  const { settings } = useSettings();
  const [range, setRange] = useState(live ? "live" : "1h");
  const [zoom, setZoom] = useState<[number, number] | null>(null);
  const [drag, setDrag] = useState<[number, number] | null>(null);
  const [hist, setHist] = useState<T[]>([]);
  const isLive = range === "live" && !zoom;
  const span = zoom ? zoom[1] - zoom[0] : isLive ? LIVE : RANGES[range];

  useEffect(() => {
    if (isLive) { onData?.(null); return; }
    let on = true;
    const to = zoom ? zoom[1] : null;
    const load = () => (read ? read(span, to) : call<T[]>("history", { secs: span, to })).then((d) => { if (on) { setHist(d); onData?.(d); } });
    load();
    // a zoomed window is in the past: nothing new to fetch
    const id = zoom ? 0 : setInterval(load, span <= 3600 ? 10000 : 30000);
    return () => { on = false; clearInterval(id); };
  }, [range, zoom]);

  const locale = settings.language === "fr" ? "fr-FR" : "en-US";
  const fmtTs = (ts: number) =>
    new Date(ts * 1000).toLocaleString(locale,
      span > 86400 ? { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" }
      : span <= 1800 ? { hour: "2-digit", minute: "2-digit", second: "2-digit" }
      : { hour: "2-digit", minute: "2-digit" });
  const data = (isLive ? live! : hist).map((s) => ({ ts: s.ts, src: s, ...Object.fromEntries(series.map((x) => [x.key, x.get(s) > 0 ? x.get(s) : null])) }));
  // 0 = nothing drawn: a zero would still paint a coloured line along the stack
  const label = (e: any) => (e?.activeLabel != null ? Number(e.activeLabel) : null);
  const endDrag = () => {
    if (drag && Math.abs(drag[1] - drag[0]) >= 60) setZoom([Math.min(...drag), Math.max(...drag)]);
    else if (drag) onPick?.(drag[1], Math.max(1, Math.floor(span / 300)));
    setDrag(null);
  };

  return (
    <Card title={title} right={
      <div className="row" style={{ gap: 8 }}>
        {onPick && (zoom || picked != null) && <button className="btn sm primary" onClick={() => { setZoom(null); onPick(null, 0); }}><Radio size={14} />{t("Actuel")}</button>}
        {zoom && <button className="btn sm" onClick={() => setZoom(null)}><ZoomOut size={14} />{t("Réinitialiser le zoom")}</button>}
        <Seg value={zoom ? "" : range} onChange={(r) => { setZoom(null); setRange(r); }}
          options={[...(live ? [["live", t("Direct")] as [string, string]] : []), ...Object.keys(RANGES).map((k): [string, string] => [k, settings.language === "en" ? k.replace("j", "d") : k])]} />
        {right}
      </div>
    }>
      {data.length < 2 ? (
        <Empty icon={<MemoryStick size={24} />} title={t("Pas encore d'historique")}>{t("Une mesure est enregistrée toutes les 5 s.")}</Empty>
      ) : view ? view(isLive ? live! : hist, fmtTs) : (
        <>
          <div style={{ height, userSelect: "none", cursor: onPick ? "pointer" : undefined }}>
            <ResponsiveContainer>
              <AreaChart data={data} margin={{ top: 6, right: 6, left: 0, bottom: 0 }}
                onMouseDown={(e: any) => { const v = label(e); if (v != null) setDrag([v, v]); }}
                onMouseMove={(e: any) => { const v = label(e); if (drag && v != null) setDrag([drag[0], v]); }}
                onMouseUp={endDrag} onMouseLeave={() => setDrag(null)}>
                {overlay && <defs>{series.map((x) => <linearGradient key={x.key} id={`ov-${x.key}`} x1="0" x2="0" y1="0" y2="1"><stop offset="0" stopColor={x.color} stopOpacity={0.35} /><stop offset="1" stopColor={x.color} stopOpacity={0} /></linearGradient>)}</defs>}
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis dataKey="ts" type="number" scale="time" domain={["dataMin", "dataMax"]} tickCount={7} tickFormatter={fmtTs} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={50} />
                <YAxis domain={max ? [0, max] : undefined} ticks={max ? [0, 1, 2, 3, 4].map((i) => (max * i) / 4) : undefined} allowDataOverflow tickFormatter={fmt} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} width={58} />
                <Tooltip content={<ChartTip fmt={fmtTs} val={fmt} note={note} last={clickable} />} cursor={{ stroke: "var(--border-strong)" }} />
                {/* keyed by position: recharts stacks in mounting order, a new ranking must not remount them */}
                {series.map((x, i) => (
                  <Area key={i} type="monotone" dataKey={x.key} name={x.name} stackId={overlay ? undefined : "1"} stroke={x.color} strokeWidth={overlay ? 2.5 : 2} fill={overlay ? `url(#ov-${x.key})` : x.color} fillOpacity={overlay ? 1 : 0.22} connectNulls={overlay} isAnimationActive={false} />
                ))}
                {picked != null && <ReferenceLine x={picked} stroke="var(--accent)" strokeWidth={2} />}
                {drag && drag[0] !== drag[1] && <ReferenceArea x1={drag[0]} x2={drag[1]} fill="var(--accent)" fillOpacity={0.12} stroke="var(--accent)" strokeOpacity={0.5} />}
              </AreaChart>
            </ResponsiveContainer>
          </div>
          <div className="legend">
            {(clickable ? [series[0], ...series.slice(1).reverse()] : series).map((x) => (x.key === clickable
              ? <button key={x.key} type="button" className="chip" onClick={onSerie}><i className="sw" style={{ background: x.color }} />{x.name}<ListTree size={13} /></button>
              : <span key={x.key}><i className="sw" style={{ background: x.color }} />{x.name}</span>))}
            <span className="muted" style={{ marginLeft: "auto" }}>{zoom ? `${fmtTs(zoom[0])} → ${fmtTs(zoom[1])}` : t(onPick ? "Cliquez pour revenir à cet instant, glissez pour zoomer" : "Glissez sur le graphique pour zoomer")}</span>
          </div>
        </>
      )}
    </Card>
  );
}
