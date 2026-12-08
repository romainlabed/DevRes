import { useState } from "react";
import { check, Update } from "@tauri-apps/plugin-updater";
import { Bell, Cpu, Download, HardDrive, History, Monitor, Moon, Palette, Sun, EyeOff } from "lucide-react";
import { Settings as S } from "../api";
import { useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Seg, Setting, Switch, useRunner } from "../ui";

function Num({ value, onChange, min, max, step = 1, suffix }: { value: number; onChange: (v: number) => void; min: number; max: number; step?: number; suffix?: string }) {
  return (
    <div className="row" style={{ gap: 6 }}>
      <input className="input" type="number" style={{ width: 86, textAlign: "right" }} min={min} max={max} step={step} value={value}
        onChange={(e) => { const v = parseFloat(e.target.value); if (!isNaN(v)) onChange(Math.min(max, Math.max(min, v))); }} />
      {suffix && <span className="muted">{suffix}</span>}
    </div>
  );
}

export default function Settings() {
  const t = useT();
  const snap = useSnap();
  const { settings: s, update } = useSettings();
  const { run, busy } = useRunner();
  const [upd, setUpd] = useState<Update | null | undefined>(undefined);
  const [excl, setExcl] = useState(s.exclusions.join("\n"));
  const mod = (p: Partial<S["modules"]>) => update({ modules: { ...s.modules, ...p } });
  const al = (p: Partial<S["alerts"]>) => update({ alerts: { ...s.alerts, ...p } });
  const volumes = snap?.storage?.volumes ?? [];

  return (
    <div className="page">
      <div className="page-head"><div><h1>{t("Paramètres")}</h1></div></div>
      <div className="grid g2">
        <div className="stack">
          <Card title={t("Apparence")} icon={<Palette size={16} />}>
            <Setting title={t("Thème")}>
              <Seg value={s.theme} onChange={(v) => update({ theme: v })} options={[["system", <><Monitor size={14} />{t("Système")}</>], ["light", <><Sun size={14} />{t("Clair")}</>], ["dark", <><Moon size={14} />{t("Sombre")}</>]]} />
            </Setting>
            <Setting title={t("Langue")}>
              <Seg value={s.language} onChange={(v) => update({ language: v })} options={[["fr", "Français"], ["en", "English"]]} />
            </Setting>
          </Card>

          <Card title={t("Exécution")} icon={<Cpu size={16} />}>
            <Setting title={t("Collecte en arrière-plan")} desc={t("Continue à mesurer quand la fenêtre est fermée (icône dans la barre des tâches). Sinon, seulement quand elle est ouverte.")}>
              <Switch checked={s.background} onChange={(v) => update({ background: v })} />
            </Setting>
            <Setting title={t("Démarrer avec Windows")}><Switch checked={s.autostart} onChange={(v) => update({ autostart: v })} /></Setting>
            <Setting title={t("Démarrer réduite")}><Switch checked={s.start_minimized} onChange={(v) => update({ start_minimized: v })} /></Setting>
            <Setting title={t("Fréquence fenêtre ouverte")}><Num value={s.interval_fg_ms / 1000} min={1} max={60} onChange={(v) => update({ interval_fg_ms: v * 1000 })} suffix="s" /></Setting>
            <Setting title={t("Fréquence en arrière-plan")}><Num value={s.interval_bg_ms / 1000} min={10} max={3600} onChange={(v) => update({ interval_bg_ms: v * 1000 })} suffix="s" /></Setting>
          </Card>

          <Card title={t("Modules")} icon={<Cpu size={16} />}>
            <Setting title={t("Mémoire Windows")}><Switch checked={s.modules.ram_windows} onChange={(v) => mod({ ram_windows: v })} /></Setting>
            <Setting title={t("Mémoire WSL")}><Switch checked={s.modules.ram_wsl} onChange={(v) => mod({ ram_wsl: v })} /></Setting>
            <Setting title={t("Docker (conteneurs, images, volumes)")}><Switch checked={s.modules.docker} onChange={(v) => mod({ docker: v })} /></Setting>
            <Setting title={t("Stockage (volumes, disques virtuels, analyses)")}><Switch checked={s.modules.storage} onChange={(v) => mod({ storage: v })} /></Setting>
          </Card>
        </div>

        <div className="stack">
          <Card title={t("Analyses de disque")} icon={<HardDrive size={16} />}>
            {volumes.map((v) => (
              <Setting key={v.mount} title={v.mount} desc={v.label}>
                <select className="select" value={s.scan_modes[v.mount] ?? "manual"} onChange={(e) => update({ scan_modes: { ...s.scan_modes, [v.mount]: e.target.value } })}>
                  <option value="manual">{t("Manuelle")}</option>
                  <option value="scheduled">{t("Planifiée")}</option>
                  <option value="off">{t("Désactivée")}</option>
                </select>
              </Setting>
            ))}
            <Setting title={t("Fréquence des analyses planifiées")}><Num value={s.scan_every_hours} min={1} max={24 * 30} onChange={(v) => update({ scan_every_hours: v })} suffix="h" /></Setting>
            <div className="setting" style={{ display: "block" }}>
              <div className="txt"><b>{t("Dossiers exclus")}</b><small>{t("un chemin par ligne")}</small></div>
              <textarea className="input" rows={4} style={{ width: "100%", marginTop: 8 }} value={excl} onChange={(e) => setExcl(e.target.value)}
                onBlur={() => update({ exclusions: excl.split("\n").map((x) => x.trim()).filter(Boolean) })} />
            </div>
          </Card>

          <Card title={t("Alertes")} icon={<Bell size={16} />}>
            <Setting title={t("Notifications")}><Switch checked={s.alerts.enabled} onChange={(v) => al({ enabled: v })} /></Setting>
            <Setting title={t("WSL au-dessus de (Go)")}><Num value={s.alerts.wsl_total_gb} min={1} max={256} onChange={(v) => al({ wsl_total_gb: v })} /></Setting>
            <Setting title={t("dont cache au-dessus de (Go)")}><Num value={s.alerts.wsl_cache_gb} min={0} max={256} onChange={(v) => al({ wsl_cache_gb: v })} /></Setting>
            <Setting title={t("Espace libre sous (%)")}><Num value={s.alerts.disk_free_pct} min={1} max={90} onChange={(v) => al({ disk_free_pct: v })} /></Setting>
            <Setting title={t("Disque virtuel gonflé de plus de (Go)")}><Num value={s.alerts.vhdx_bloat_gb} min={1} max={1024} onChange={(v) => al({ vhdx_bloat_gb: v })} /></Setting>
          </Card>

          <Card title={t("Suggestions masquées")} icon={<EyeOff size={16} />}>
            {s.ignored.length === 0 ? <div className="muted" style={{ fontSize: 13 }}>{t("Aucune. Utilisez l'œil barré sur une ligne de Nettoyage pour ne plus la voir.")}</div> : (
              <div className="list">
                {s.ignored.map((id) => (
                  <div className="li" key={id} style={{ padding: "6px 2px" }}>
                    <span className="grow ellipsis mono" title={id} style={{ fontSize: 12.5 }}>{id.split(":").slice(1).join(":")}</span>
                    <button className="btn sm" onClick={() => update({ ignored: s.ignored.filter((x) => x !== id) })}>{t("Réafficher")}</button>
                  </div>
                ))}
              </div>
            )}
          </Card>

          <Card title={t("Historique")} icon={<History size={16} />}>
            <Setting title={t("Conservation")}><Num value={s.retention_days} min={1} max={365} onChange={(v) => update({ retention_days: v })} suffix={t("jours")} /></Setting>
          </Card>

          <Card title={t("Mises à jour")} icon={<Download size={16} />}>
            <Setting title={upd ? t("Version {v} disponible", { v: upd.version }) : upd === null ? t("Vous avez la dernière version.") : t("Mises à jour")}>
              {upd ? (
                <button className="btn primary" disabled={busy === "inst"} onClick={() => run("inst", async () => { await upd.downloadAndInstall(); })}>
                  <BusyIcon on={busy === "inst"} icon={<Download size={15} />} />{t("Installer et redémarrer")}
                </button>
              ) : (
                <button className="btn" disabled={busy === "chk"} onClick={() => run("chk", () => check(), { done: (u) => { setUpd(u); return u ? t("Version {v} disponible", { v: u.version }) : t("Vous avez la dernière version."); } })}>
                  <BusyIcon on={busy === "chk"} icon={<Download size={15} />} />{t("Vérifier")}
                </button>
              )}
            </Setting>
          </Card>
        </div>
      </div>
    </div>
  );
}
