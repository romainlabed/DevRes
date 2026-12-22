import { useEffect, useState } from "react";
import { Ban, FileText, Gauge, Power, RotateCcw, Save, Settings2, Trash2, Wand2 } from "lucide-react";
import { call } from "../api";
import { useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, PillMenu, Setting, Switch, useRunner } from "../ui";

type Cfg = { path: string; text: string; memory: string | null; swap: string | null; processors: string | null; autoMemoryReclaim: string | null; sparseVhd: string | null; vmIdleTimeout: string | null };
// .wslconfig section of each key (https://learn.microsoft.com/windows/wsl/wsl-config)
const SECTION: Record<string, string> = { memory: "wsl2", swap: "wsl2", processors: "wsl2", vmIdleTimeout: "wsl2", autoMemoryReclaim: "experimental", sparseVhd: "experimental" };

const gbOf = (s: string | null) => {
  if (!s) return null;
  const m = /^(\d+(?:\.\d+)?)\s*(GB|MB|TB)?$/i.exec(s.trim());
  if (!m) return null;
  const n = parseFloat(m[1]);
  const u = (m[2] ?? "GB").toUpperCase();
  return u === "MB" ? n / 1024 : u === "TB" ? n * 1024 : n;
};

/** Slider with an "Auto" chip: auto = key left out of .wslconfig, WSL uses its default (shown ghosted). Dragging customizes. */
function Slider({ value, onChange, min, max, unit, defVal, t }: { value: number | null; onChange: (v: number | null) => void; min: number; max: number; unit: string; defVal: number; t: (k: string) => string }) {
  const on = value != null;
  const v = on ? value : Math.min(max, Math.max(min, defVal));
  const p = max > min ? ((v - min) / (max - min)) * 100 : 0;
  return (
    <div className={`wsl-slider ${on ? "" : "auto"}`}>
      <button type="button" className="auto-chip" aria-pressed={!on} onClick={() => onChange(on ? null : v)}
        title={on ? t("Revenir à la valeur par défaut de WSL") : t("Valeur par défaut de WSL : glissez pour la changer")}>
        {on ? <RotateCcw size={12} /> : <Wand2 size={12} />}{t("Auto")}
      </button>
      <div className="range-wrap">
        <input type="range" min={min} max={max} value={v} style={{ ["--p" as string]: `${p}%` }} onChange={(e) => onChange(+e.target.value)} aria-label={unit} />
        <div className="range-ends"><span>{min}{unit && ` ${unit}`}</span><span>{max}{unit && ` ${unit}`}</span></div>
      </div>
      <div className="range-val"><b>{v}</b>{unit && <small>{unit}</small>}</div>
    </div>
  );
}

export default function WslSettings() {
  const t = useT();
  const snap = useSnap();
  const { run, busy } = useRunner();
  const [cfg, setCfg] = useState<Cfg | null>(null);
  const [mem, setMem] = useState<number | null>(null);
  const [swap, setSwap] = useState<number | null>(null);
  const [cpu, setCpu] = useState<number | null>(null);
  const [reclaim, setReclaim] = useState<string>("");
  const [sparse, setSparse] = useState(false);
  const [idle, setIdle] = useState<number | null>(null);
  const [saved, setSaved] = useState(false);

  const load = () => call<Cfg>("wslconfig_get").then((c) => {
    setCfg(c);
    setMem(gbOf(c.memory) && Math.round(gbOf(c.memory)!));
    setSwap(c.swap != null ? Math.round(gbOf(c.swap) ?? 0) : null);
    setCpu(c.processors ? parseInt(c.processors) : null);
    setReclaim(c.autoMemoryReclaim ?? "");
    setSparse(c.sparseVhd === "true");
    setIdle(c.vmIdleTimeout ? Math.round(parseInt(c.vmIdleTimeout) / 1000) : null);
  });
  useEffect(() => { load(); }, []);

  const totalGb = Math.max(2, Math.floor((snap?.windows?.mem.total ?? 16 * 2 ** 30) / 2 ** 30));
  const cores = navigator.hardwareConcurrency || 8;

  const save = () => {
    const ch: [string, string, string | null][] = [
      [SECTION.memory, "memory", mem != null ? `${mem}GB` : null],
      [SECTION.swap, "swap", swap != null ? `${swap}GB` : null],
      [SECTION.processors, "processors", cpu != null ? `${cpu}` : null],
      [SECTION.autoMemoryReclaim, "autoMemoryReclaim", reclaim || null],
      [SECTION.sparseVhd, "sparseVhd", sparse ? "true" : null],
      [SECTION.vmIdleTimeout, "vmIdleTimeout", idle != null ? `${idle * 1000}` : null],
    ];
    run("save", () => call<string>("wslconfig_set", { changes: ch }), { done: (bak) => { setSaved(true); load(); return t("Modifications enregistrées. Sauvegarde : {p}", { p: bak }); } });
  };

  const running = (snap?.wsl.distros ?? []).filter((d) => d.running).map((d) => d.name);
  const containers = (snap?.docker?.engines ?? []).flatMap((e) => (e.containers ?? []).filter((c) => c.state === "running").map((c) => `${c.name} (Docker)`));

  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Réglages WSL")}</h1><p className="mono">{cfg?.path}</p></div>
        <div className="actions">
          <button className="btn" disabled={busy === "sd"} onClick={() => run("sd", () => call("wsl_shutdown"), {
            confirm: { title: t("Arrêter WSL ?"), body: t("Ce qui va s'arrêter :"), steps: [...running.map((d) => `${t("distribution")} ${d}`), ...containers], danger: true },
          })}><BusyIcon on={busy === "sd"} icon={<Power size={15} />} />{t("Redémarrer WSL maintenant")}</button>
          <button className="btn primary" disabled={busy === "save"} onClick={save}><BusyIcon on={busy === "save"} icon={<Save size={15} />} />{t("Enregistrer")}</button>
        </div>
      </div>
      {saved && <div className="note acc" style={{ marginBottom: 16 }}>{t("Les changements s'appliquent au prochain démarrage de WSL.")}</div>}
      <div className="grid g-2-1">
        <Card title={t("Limites de la VM WSL")}>
          <Setting title={t("Mémoire max")} desc="memory"><Slider t={t} value={mem} onChange={setMem} min={1} max={totalGb} unit="Go" defVal={Math.floor(totalGb / 2)} /></Setting>
          <Setting title={t("Swap")} desc="swap"><Slider t={t} value={swap} onChange={setSwap} min={0} max={32} unit="Go" defVal={Math.round(totalGb / 4)} /></Setting>
          <Setting title={t("Processeurs")} desc={<>processors · {t("conseil : {n} sur {m}, pour garder de la place aux apps Windows", { n: Math.max(1, Math.round(cores * 0.8)), m: cores })}</>}><Slider t={t} value={cpu} onChange={setCpu} min={1} max={cores} unit="" defVal={cores} /></Setting>
          <Setting title={t("Délai avant arrêt de la VM inactive")} desc="vmIdleTimeout"><Slider t={t} value={idle} onChange={setIdle} min={0} max={600} unit="s" defVal={60} /></Setting>
          <Setting title={t("Récupération auto de la mémoire")} desc="autoMemoryReclaim">
            <PillMenu label="autoMemoryReclaim" value={reclaim} onChange={setReclaim} options={[
              { value: "", icon: <Settings2 size={13} />, label: t("Par défaut"), hint: t("ce que WSL choisit") },
              { value: "gradual", icon: <Gauge size={13} />, label: t("Progressive"), hint: t("rend la mémoire petit à petit (gradual)") },
              { value: "dropCache", icon: <Trash2 size={13} />, label: t("Vider le cache"), hint: t("libère le cache dès que la VM se calme (dropCache)") },
              { value: "disabled", icon: <Ban size={13} />, label: t("Désactivée"), hint: t("ne rend rien à Windows (disabled)") },
            ]} />
          </Setting>
          <Setting title={t("Nouveaux disques en sparse")} desc={t("Le mode sparse ne s'applique qu'aux nouvelles distributions ; pour les existantes, utilisez la page Stockage.")}>
            <Switch checked={sparse} onChange={setSparse} label="sparseVhd" />
          </Setting>
          <div className="note" style={{ marginTop: 10 }}>{t("Les autres réglages de votre .wslconfig sont conservés tels quels.")}</div>
        </Card>
        <Card title={t("Fichier actuel")} icon={<FileText size={16} />}>
          <pre className="json">{cfg?.text || "—"}</pre>
        </Card>
      </div>
    </div>
  );
}
