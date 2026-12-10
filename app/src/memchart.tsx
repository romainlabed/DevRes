// Memory history chart shared by the Overview and Memory pages: preset ranges, and drag on the chart to zoom into any window.
import { ReactNode, useEffect, useState } from "react";
import { Area, AreaChart, CartesianGrid, ReferenceArea, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { MemoryStick, ZoomOut } from "lucide-react";
import { bytes, call, Sample } from "./api";
import { useSettings } from "./App";
import { useT } from "./i18n";
import { Card, ChartTip, Empty, Seg } from "./ui";

/** Preset ranges in seconds; samples are kept 7 days (history.rs SAMPLE_DAYS). */
export const RANGES: Record<string, number> = { "15m": 900, "1h": 3600, "6h": 6 * 3600, "24h": 86400, "7j": 7 * 86400 };

export type Serie = { key: string; name: string; color: string; get: (s: Sample) => number };

/** `max`: the PC's RAM, fixed at the top of the axis so the chart reads as a share of it. */
/** `fill`: the chart grows to the card's height (a grid row taller than `height`), `height` being its minimum. */
export function MemoryChart({ title, series, height = 260, right, max, fill }: { title: ReactNode; series: Serie[]; height?: number | string; right?: ReactNode; max?: number; fill?: boolean }) {
  const t = useT();
  const { settings } = useSettings();
  const [range, setRange] = useState("1h");
  const [zoom, setZoom] = useState<[number, number] | null>(null);
  const [drag, setDrag] = useState<[number, number] | null>(null);
  const [hist, setHist] = useState<Sample[]>([]);
  const span = zoom ? zoom[1] - zoom[0] : RANGES[range];

  useEffect(() => {
    const load = () => call<Sample[]>("history", { secs: span, to: zoom ? zoom[1] : null }).then(setHist);
    load();
    if (zoom) return; // a zoomed window is in the past: nothing new to fetch
    const id = setInterval(load, span <= 3600 ? 10000 : 30000);
    return () => clearInterval(id);
  }, [range, zoom]);

  const locale = settings.language === "fr" ? "fr-FR" : "en-US";
  const fmtTs = (ts: number) =>
    new Date(ts * 1000).toLocaleString(locale,
      span > 86400 ? { day: "2-digit", month: "short", hour: "2-digit", minute: "2-digit" }
      : span <= 1800 ? { hour: "2-digit", minute: "2-digit", second: "2-digit" }
      : { hour: "2-digit", minute: "2-digit" });
  const data = hist.map((s) => ({ ts: s.ts, ...Object.fromEntries(series.map((x) => [x.key, x.get(s) > 0 ? x.get(s) : null])) }));
  // 0 = nothing drawn: a zero would still paint a coloured line along the stack
  const label = (e: any) => (e?.activeLabel != null ? Number(e.activeLabel) : null);
  const endDrag = () => {
    if (drag && Math.abs(drag[1] - drag[0]) >= 60) setZoom([Math.min(...drag), Math.max(...drag)]);
    setDrag(null);
  };

  return (
    <Card title={title} className={fill ? "chart-fill" : ""} right={
      <div className="row" style={{ gap: 8 }}>
        {zoom && <button className="btn sm" onClick={() => setZoom(null)}><ZoomOut size={14} />{t("Réinitialiser le zoom")}</button>}
        <Seg value={zoom ? "" : range} onChange={(r) => { setZoom(null); setRange(r); }}
          options={Object.keys(RANGES).map((k) => [k, settings.language === "en" ? k.replace("j", "d") : k])} />
        {right}
      </div>
    }>
      {data.length < 2 ? (
        <Empty icon={<MemoryStick size={24} />} title={t("Pas encore d'historique")}>{t("Une mesure est enregistrée toutes les 5 s.")}</Empty>
      ) : (
        <>
          <div style={fill ? { flex: "1 1 0", minHeight: height, userSelect: "none" } : { height, userSelect: "none" }}>
            <ResponsiveContainer>
              <AreaChart data={data} margin={{ top: 6, right: 6, left: 0, bottom: 0 }}
                onMouseDown={(e: any) => { const v = label(e); if (v != null) setDrag([v, v]); }}
                onMouseMove={(e: any) => { const v = label(e); if (drag && v != null) setDrag([drag[0], v]); }}
                onMouseUp={endDrag} onMouseLeave={() => setDrag(null)}>
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis dataKey="ts" type="number" scale="time" domain={["dataMin", "dataMax"]} tickCount={7} tickFormatter={fmtTs} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={50} />
                <YAxis domain={max ? [0, max] : undefined} ticks={max ? [0, 1, 2, 3, 4].map((i) => (max * i) / 4) : undefined} allowDataOverflow tickFormatter={(v) => bytes(v, 0)} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} width={58} />
                <Tooltip content={<ChartTip fmt={fmtTs} />} cursor={{ stroke: "var(--border-strong)" }} />
                {series.map((x) => (
                  <Area key={x.key} type="monotone" dataKey={x.key} name={x.name} stackId="1" stroke={x.color} strokeWidth={2} fill={x.color} fillOpacity={0.22} isAnimationActive={false} />
                ))}
                {drag && drag[0] !== drag[1] && <ReferenceArea x1={drag[0]} x2={drag[1]} fill="var(--accent)" fillOpacity={0.12} stroke="var(--accent)" strokeOpacity={0.5} />}
              </AreaChart>
            </ResponsiveContainer>
          </div>
          <div className="legend">
            {series.map((x) => <span key={x.key}><i className="sw" style={{ background: x.color }} />{x.name}</span>)}
            <span className="muted" style={{ marginLeft: "auto" }}>{zoom ? `${fmtTs(zoom[0])} → ${fmtTs(zoom[1])}` : t("Glissez sur le graphique pour zoomer")}</span>
          </div>
        </>
      )}
    </Card>
  );
}
