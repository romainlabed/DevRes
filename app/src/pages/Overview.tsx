import { useEffect, useState } from "react";
import { ArrowRight, Box, Cpu, Database, HardDrive, MemoryStick, Package, Sparkles, Trash2, Zap } from "lucide-react";
import { bytes, call, Candidate, pct } from "../api";
import { useNav, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Meter, Stat, useRunner } from "../ui";
import { MemoryChart } from "../memchart";
import { CandidateRow } from "./Candidates";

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
      hint={vm ? t("Cache WSL · cliquer pour le vider") : t("WSL arrêté")} onClick={drop} disabled={!vm || busy === "drop"} />
  );
}

export default function Overview() {
  const t = useT();
  const snap = useSnap();
  const go = useNav();
  const { items, reload } = useCandidates();

  const w = snap?.windows?.mem;
  const vm = snap?.wsl.vm;
  const diskGain = (items ?? []).filter((c) => c.resource === "disk").reduce((a, c) => a + c.gain, 0);
  const vols = snap?.storage?.volumes ?? [];
  const volTotal = vols.reduce((a, v) => a + v.total, 0);
  const volFree = vols.reduce((a, v) => a + v.free, 0);
  const vhdx = snap?.storage?.vhdx ?? [];
  const dockerDisk = (snap?.docker?.engines ?? []).reduce((a, e) => {
    const df = e.df;
    if (!df) return a;
    return a + df.layers_size + df.volumes.reduce((x, v) => x + v.size, 0) + df.build_cache.reduce((x, b) => x + b.size, 0) + df.containers.reduce((x, c) => x + (c.size_rw ?? 0), 0);
  }, 0);
  const winApps = w ? Math.max(0, w.used - w.vmmem) : 0;

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Vue d'ensemble")}</h1>
          <p>{w ? `${bytes(w.used)} ${t("utilisée sur")} ${bytes(w.total)}` : t("Collecte en cours…")}</p>
        </div>
      </div>

      <div className="section-title"><MemoryStick size={15} />{t("Mémoire")}</div>
      <div className="grid g4">
        <Stat label={t("RAM Windows")} icon={<MemoryStick size={15} />} value={w?.used} hint={w ? `${Math.round(pct(w.used, w.total))} % ${t("utilisée sur")} ${bytes(w.total)}` : "—"} />
        <Stat label={t("Programmes WSL")} icon={<Cpu size={15} />} value={vm?.real} hint={t("mémoire réellement utilisée")} />
        <Stat label={t("RAM libre")} icon={<Zap size={15} />} value={w?.available} hint={w ? `${Math.round(pct(w.available, w.total))} % ${t("de la RAM")}` : "—"} />
        <FreeRamTile onDone={reload} />
      </div>

      <div className="grid g-2-1 mt">
        <MemoryChart title={t("Historique de la mémoire")} height={250} max={w?.total} fill
          right={<button className="btn ghost sm" onClick={() => go("memory")}>{t("Détails")}<ArrowRight size={14} /></button>}
          series={[
            { key: "apps", name: t("Apps Windows"), color: "var(--s1)", get: (s) => s.win_used - s.wsl_real - s.wsl_cache },
            { key: "real", name: t("Programmes WSL"), color: "var(--s2)", get: (s) => s.wsl_real - s.docker_mem },
            { key: "docker", name: t("Conteneurs Docker"), color: "var(--s5)", get: (s) => s.docker_mem },
            { key: "cache", name: t("Cache WSL (récupérable)"), color: "var(--s3)", get: (s) => s.wsl_cache },
          ]} />

        <Card title={t("Répartition de la RAM Windows")} right={<button className="btn ghost sm" onClick={() => go("memory")}>{t("Détails")}<ArrowRight size={14} /></button>}>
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

      <div className="section-title"><HardDrive size={15} />{t("Stockage")}</div>
      <div className="grid g4">
        <Stat label={t("Disques Windows")} icon={<HardDrive size={15} />} value={vols.length ? volTotal - volFree : undefined}
          hint={vols.length ? `${bytes(volFree)} ${t("libres sur")} ${bytes(volTotal)}` : "—"} />
        <Stat label={t("Disques WSL (VHDX)")} icon={<Database size={15} />} value={vhdx.length ? vhdx.reduce((a, d) => a + d.allocated, 0) : undefined}
          hint={vhdx.length ? `${vhdx.length} ${t("disque(s) virtuel(s)")}` : "—"} />
        <Stat label={t("Docker")} icon={<Package size={15} />} value={snap?.docker?.engines.some((e) => e.df) ? dockerDisk : undefined}
          hint={t("images, volumes et cache de build")} />
        <Stat hero label={t("Récupérable sur disque")} icon={<Trash2 size={15} />} value={items ? diskGain : undefined}
          hint={t("ouvrir le nettoyage")} onClick={() => go("candidates")} />
      </div>

      <div className="grid g-2-1 mt">
        <Card title={t("À nettoyer en priorité")} icon={<HardDrive size={16} />} right={<button className="btn ghost sm" onClick={() => go("candidates")}>{t("Tout voir")}<ArrowRight size={14} /></button>}>
          {items && items.length === 0 && <Empty icon={<Sparkles size={24} />} title={t("Rien à signaler")}>{t("Aucun candidat pour l'instant.")}</Empty>}
          {!items && <div className="skeleton" style={{ height: 120 }} />}
          <div className="list">{(items ?? []).slice(0, 5).map((c) => <CandidateRow key={c.id} c={c} onDone={reload} />)}</div>
        </Card>
        <Card title={t("Volumes")} icon={<Box size={16} />} right={<button className="btn ghost sm" onClick={() => go("storage")}>{t("Tout voir")}<ArrowRight size={14} /></button>}>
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
