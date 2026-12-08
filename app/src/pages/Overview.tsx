import { useEffect, useState } from "react";
import { Area, AreaChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { ArrowRight, Cpu, Eraser, HardDrive, MemoryStick, Sparkles, Zap } from "lucide-react";
import { bytes, call, Candidate, pct, Sample } from "../api";
import { useNav, useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, ChartTip, Empty, Meter, Seg, Stat, useRunner } from "../ui";
import { CandidateRow } from "./Candidates";

const RANGES: Record<string, number> = { "1h": 3600, "24h": 86400, "7j": 7 * 86400, "30j": 30 * 86400 };

export function useCandidates() {
  const snap = useSnap();
  const [items, setItems] = useState<Candidate[] | null>(null);
  const [observed, setObserved] = useState(0);
  const reload = () => call<{ items: Candidate[]; observed_secs: number }>("get_candidates").then((r) => { setItems(r.items); setObserved(r.observed_secs); });
  const ready = !!snap;
  useEffect(() => { if (ready) reload(); }, [ready]);
  return { items, observed, reload };
}

export default function Overview() {
  const t = useT();
  const snap = useSnap();
  const go = useNav();
  const { settings } = useSettings();
  const { run, busy } = useRunner();
  const [range, setRange] = useState("24h");
  const [hist, setHist] = useState<Sample[]>([]);
  const { items, reload } = useCandidates();

  useEffect(() => {
    const load = () => call<Sample[]>("history", { secs: RANGES[range] }).then(setHist);
    load();
    const id = setInterval(load, 30000);
    return () => clearInterval(id);
  }, [range]);

  const w = snap?.windows?.mem;
  const vm = snap?.wsl.vm;
  const diskGain = (items ?? []).filter((c) => c.resource === "disk").reduce((a, c) => a + c.gain, 0);
  const reclaim = (vm?.cache ?? 0) + diskGain;
  const winApps = w ? Math.max(0, w.used - w.vmmem) : 0;
  const locale = settings.language === "fr" ? "fr-FR" : "en-US";
  const fmtTs = (ts: number) =>
    new Date(ts * 1000).toLocaleString(locale, RANGES[range] > 86400 ? { day: "2-digit", month: "short", hour: "2-digit" } : { hour: "2-digit", minute: "2-digit" });
  const chart = hist.map((s) => ({ ts: s.ts, apps: Math.max(0, s.win_used - s.wsl_real - s.wsl_cache), real: s.wsl_real, cache: s.wsl_cache }));

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Vue d'ensemble")}</h1>
          <p>{w ? `${bytes(w.used)} ${t("utilisée sur")} ${bytes(w.total)}` : t("Collecte en cours…")}</p>
        </div>
        <div className="actions">
          <button className="btn" disabled={!vm || busy === "drop"} onClick={() =>
            run("drop", () => call("drop_caches", { level: 3 }), {
              confirm: { title: t("Vider le cache WSL ?"), body: t("Linux libère le cache disque de la VM. Rien n'est arrêté ; les prochains accès disque seront un peu plus lents le temps que le cache se reconstruise.") },
              done: () => { reload(); return t("Cache vidé"); },
            })}>
            <BusyIcon on={busy === "drop"} icon={<Eraser size={15} />} />{t("Vider le cache")}
          </button>
        </div>
      </div>

      <div className="grid g4">
        <Stat label={t("RAM Windows")} icon={<MemoryStick size={15} />} value={w?.used} hint={w ? `${Math.round(pct(w.used, w.total))} % ${t("utilisée sur")} ${bytes(w.total)}` : "—"} />
        <Stat label={t("Programmes WSL")} icon={<Cpu size={15} />} value={vm?.real} hint={t("mémoire réellement utilisée")} />
        <Stat label={t("Cache WSL")} icon={<Zap size={15} />} value={vm?.cache} hint={t("récupérable en un clic")} />
        <Stat hero label={t("Récupérable maintenant")} icon={<Sparkles size={15} />} value={reclaim} hint={t("RAM + disque")} />
      </div>

      <div className="grid g-2-1 mt">
        <Card title={t("Historique de la mémoire")} right={<Seg value={range} onChange={setRange} options={Object.keys(RANGES).map((k) => [k, settings.language === "en" ? k.replace("j", "d") : k])} />}>
          {chart.length < 2 ? (
            <Empty icon={<MemoryStick size={24} />} title={t("Pas encore d'historique")}>{t("Les mesures s'accumulent toutes les 30 s.")}</Empty>
          ) : (
            <>
              <div style={{ height: 250 }}>
                <ResponsiveContainer>
                  <AreaChart data={chart} margin={{ top: 6, right: 6, left: 0, bottom: 0 }}>
                    <CartesianGrid stroke="var(--grid)" vertical={false} />
                    <XAxis dataKey="ts" tickFormatter={fmtTs} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={40} />
                    <YAxis tickFormatter={(v) => bytes(v, 0)} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} width={58} />
                    <Tooltip content={<ChartTip fmt={fmtTs} />} cursor={{ stroke: "var(--border-strong)" }} />
                    <Area type="monotone" dataKey="apps" name={t("Apps Windows")} stackId="1" stroke="var(--s1)" strokeWidth={2} fill="var(--s1)" fillOpacity={0.22} />
                    <Area type="monotone" dataKey="real" name={t("Programmes WSL")} stackId="1" stroke="var(--s2)" strokeWidth={2} fill="var(--s2)" fillOpacity={0.22} />
                    <Area type="monotone" dataKey="cache" name={t("Cache WSL (récupérable)")} stackId="1" stroke="var(--s3)" strokeWidth={2} fill="var(--s3)" fillOpacity={0.22} />
                  </AreaChart>
                </ResponsiveContainer>
              </div>
              <div className="legend">
                <span><i className="sw s1" />{t("Apps Windows")}</span>
                <span><i className="sw s2" />{t("Programmes WSL")}</span>
                <span><i className="sw s3" />{t("Cache WSL (récupérable)")}</span>
              </div>
            </>
          )}
        </Card>

        <Card title={t("Répartition de la RAM Windows")}>
          {w ? (
            <>
              <Meter total={w.total} parts={[[winApps, "m1"], [w.vmmem, "m2"]]} label={t("Répartition de la RAM Windows")} />
              <div className="legend" style={{ flexDirection: "column", gap: 8 }}>
                <span><i className="sw s1" />{t("Apps Windows")}<b style={{ marginLeft: "auto" }}>{bytes(winApps)}</b></span>
                <span><i className="sw s2" />{t("VM WSL")} (vmmemWSL)<b style={{ marginLeft: "auto" }}>{bytes(w.vmmem)}</b></span>
                <span><i className="sw free" />{t("Libre")}<b style={{ marginLeft: "auto" }}>{bytes(w.available)}</b></span>
                <span className="muted">{t("En attente (standby)")}<b style={{ marginLeft: "auto" }}>{bytes(w.standby)}</b></span>
                <span className="muted">{t("Compressée")}<b style={{ marginLeft: "auto" }}>{bytes(w.compressed)}</b></span>
              </div>
              <div className="card-head" style={{ marginTop: 18, marginBottom: 6 }}><h2>{t("Apps Windows les plus gourmandes")}</h2></div>
              <div className="list">
                {(snap?.windows?.groups ?? []).slice(0, 6).map((g) => (
                  <div className="li" key={g.name} style={{ padding: "7px 2px" }}>
                    <span className="grow ellipsis name">{g.name}{g.count > 1 && <span className="muted"> ×{g.count}</span>}</span>
                    <Meter thin total={snap!.windows!.groups[0].mem} parts={[[g.mem, "m1"]]} />
                    <span className="num" style={{ minWidth: 70, textAlign: "right" }}>{bytes(g.mem)}</span>
                  </div>
                ))}
              </div>
            </>
          ) : <div className="skeleton" style={{ height: 200 }} />}
        </Card>
      </div>

      <div className="grid g-2-1 mt">
        <Card title={t("À couper en priorité")} icon={<HardDrive size={16} />} right={<button className="btn ghost sm" onClick={() => go("candidates")}>{t("Tout voir")}<ArrowRight size={14} /></button>}>
          {items && items.length === 0 && <Empty icon={<Sparkles size={24} />} title={t("Rien à signaler")}>{t("Aucun candidat pour l'instant.")}</Empty>}
          {!items && <div className="skeleton" style={{ height: 120 }} />}
          <div className="list">{(items ?? []).slice(0, 5).map((c) => <CandidateRow key={c.id} c={c} onDone={reload} />)}</div>
        </Card>
        <Card title={t("Stockage")} icon={<HardDrive size={16} />} right={<button className="btn ghost sm" onClick={() => go("storage")}>{t("Tout voir")}<ArrowRight size={14} /></button>}>
          <div className="stack" style={{ gap: 14 }}>
            {(snap?.storage?.volumes ?? []).map((v) => {
              const used = v.total - v.free;
              const p = pct(used, v.total);
              return (
                <div key={v.mount}>
                  <div className="row" style={{ marginBottom: 6 }}>
                    <b>{v.mount}</b><span className="muted ellipsis">{v.label}</span>
                    <span className="grow" />
                    <span className="muted">{bytes(v.free)} {t("libres sur")} {bytes(v.total)}</span>
                  </div>
                  <Meter thin total={v.total} parts={[[used, p > 90 ? "bad" : p > 80 ? "warn" : "acc"]]} />
                </div>
              );
            })}
          </div>
        </Card>
      </div>
    </div>
  );
}
