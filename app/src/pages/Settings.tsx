import { ReactNode, useEffect, useRef, useState } from "react";
import { check, Update } from "@tauri-apps/plugin-updater";
import { AppWindow, Bell, Cog, Cpu, Sparkles, Download, HardDrive, Monitor, Moon, Palette, Plug, Sun, EyeOff, ShieldAlert, PackageX, BrushCleaning, Wrench, ScanSearch, ScrollText, RefreshCw, Copy, FolderOpen, Zap } from "lucide-react";
import { call, Look, Settings as S } from "../api";
import { useSettings, useSnap } from "../App";
import { applyStyle } from "../accent";
import { StyleChoice, styleName } from "../stylechoice";
import { useT } from "../i18n";
import { BusyIcon, Card, PillMenu, RangeField, Seg, Setting, Switch, useRunner, useUi } from "../ui";
import { RulesCard } from "./Rules";
import { AiProviderCard, AiRightsCard, AiUsageCard, McpCard } from "./Ai";

type Tab = "appearance" | "auto" | "general" | "modules" | "storage" | "programs" | "alerts" | "ai" | "integration" | "updates" | "logs";

// the tab lives in location.hash so other screens can open one (e.g. "#ai" from the AI panel)
const fromHash = () => (location.hash.slice(1) || "appearance") as Tab;

/** Tail of devres.log: errors from the backend and the interface, for bug reports. */
function LogsCard() {
  const t = useT();
  const [log, setLog] = useState<{ path: string | null; text: string } | null>(null);
  const load = () => call<{ path: string | null; text: string }>("get_logs", { n: 300 }).then(setLog);
  useEffect(() => { load(); }, []);
  return (
    <Card title={t("Journal d'Atlas")} sub={log?.path ?? undefined} icon={<ScrollText size={16} />}
      right={<div className="row" style={{ gap: 6 }}>
        <button className="btn sm" onClick={load}><RefreshCw size={13} />{t("Actualiser")}</button>
        <button className="btn sm" disabled={!log?.text} onClick={() => navigator.clipboard.writeText(log?.text ?? "")}><Copy size={13} />{t("Copier")}</button>
        <button className="btn sm" disabled={!log?.path} onClick={() => log?.path && call("open_path", { path: log.path })}><FolderOpen size={13} />{t("Ouvrir le dossier")}</button>
      </div>}>
      <pre className="logbox">{log ? (log.text || t("Journal vide.")) : "…"}</pre>
    </Card>
  );
}

/** Style of the app, or of the active profile when it has its own: what is on screen is what changes. Saved when the picker rests. */
function StylePicker() {
  const t = useT();
  const { settings, update, profile } = useSettings();
  const owner = profile?.style ? profile : undefined;
  const shown = owner?.style ?? settings;
  const [now, setNow] = useState<Look>(shown);
  const save = useRef<(l: Look) => void>(() => {}), timer = useRef(0);
  save.current = (l) => update(owner ? { profiles: settings.profiles.map((p) => (p.id === owner.id ? { ...p, style: l } : p)) } : l);
  useEffect(() => setNow({ accent: shown.accent, backdrop: shown.backdrop }), [owner?.id]);
  const pick = (l: Look, wait = 0) => {
    setNow(l); applyStyle(l);
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => save.current(l), wait);
  };
  const known = styleName(now);
  return (
    <Card title={owner ? t("Style du profil {name}", { name: owner.name }) : t("Style")} icon={<Palette size={16} />}
      sub={owner ? t("Ce profil est actif : vous changez son style. Celui de l'app revient quand vous le quittez.") : t("Un clic change toute l'app. Le vert, l'orange et le rouge qui indiquent un niveau restent les mêmes.")}
      right={<span className="badge acc">{known ? t(known) : t("Personnalisé")}</span>}>
      <StyleChoice value={now} onPick={pick} />
    </Card>
  );
}

export default function Settings() {
  const [tab, setTab] = useState<Tab>(fromHash);
  useEffect(() => {
    const on = () => setTab(fromHash());
    addEventListener("hashchange", on);
    return () => removeEventListener("hashchange", on);
  }, []);
  const t = useT();
  const snap = useSnap();
  const { settings: s, update } = useSettings();
  const { run, busy } = useRunner();
  const { toast } = useUi();
  const [upd, setUpd] = useState<Update | null | undefined>(undefined);
  const [excl, setExcl] = useState(s.exclusions.join("\n"));
  const mod = (p: Partial<S["modules"]>) => update({ modules: { ...s.modules, ...p } });
  const al = (p: Partial<S["alerts"]>) => update({ alerts: { ...s.alerts, ...p } });
  const cp = (p: Partial<S["cpu"]>) => update({ cpu: { ...s.cpu, ...p } });
  const pr = (p: Partial<S["programs"]>) => update({ programs: { ...s.programs, ...p } });
  const volumes = snap?.storage?.volumes ?? [];

  const sections: [Tab, string, string, ReactNode, ReactNode][] = [
    ["appearance", t("Apparence"), t("Thème, couleurs et langue de l'application."), <Palette size={17} />, (<>
      <Card>
        <Setting title={t("Thème")}>
          <Seg value={s.theme} onChange={(v) => update({ theme: v })} options={[["system", <><Monitor size={14} />{t("Système")}</>], ["light", <><Sun size={14} />{t("Clair")}</>], ["dark", <><Moon size={14} />{t("Sombre")}</>]]} />
        </Setting>
        <Setting title={t("Langue")} desc={t("Utilisée aussi par l'assistant IA.")}>
          <Seg value={s.language} onChange={(v) => update({ language: v })} options={[["fr", "Français"], ["en", "English"]]} />
        </Setting>
      </Card>
      <StylePicker />
    </>)],
    ["general", t("Général"), t("Démarrage, collecte des mesures et historique."), <Cog size={17} />, (<>
      <Card>
        <Setting title={t("Collecte en arrière-plan")} desc={t("Continue à mesurer quand la fenêtre est fermée (icône dans la barre des tâches). Sinon, seulement quand elle est ouverte.")}>
          <Switch checked={s.background} onChange={(v) => update({ background: v })} />
        </Setting>
        <Setting title={t("Démarrer avec Windows")}><Switch checked={s.autostart} onChange={(v) => update({ autostart: v })} /></Setting>
        <Setting title={t("Démarrer réduite")}><Switch checked={s.start_minimized} onChange={(v) => update({ start_minimized: v })} /></Setting>
        <Setting title={t("Fréquence fenêtre ouverte")}><RangeField value={s.interval_fg_ms / 1000} min={1} max={30} def={2} onChange={(v) => update({ interval_fg_ms: v * 1000 })} unit="s" /></Setting>
        <Setting title={t("Fréquence en arrière-plan")}><RangeField value={s.interval_bg_ms / 1000} min={10} max={600} step={10} def={30} onChange={(v) => update({ interval_bg_ms: v * 1000 })} unit="s" /></Setting>
        <Setting title={t("Fréquence de l'historique des processus")} desc={t("La liste affichée en cliquant sur le graphique, gardée 7 jours. Fenêtre fermée, elle suit la fréquence en arrière-plan.")}><RangeField value={s.proc_history_secs} min={5} max={60} step={5} def={10} onChange={(v) => update({ proc_history_secs: v })} unit="s" /></Setting>
        <Setting title={t("Conservation de l'historique")}><RangeField value={s.retention_days} min={7} max={365} def={90} onChange={(v) => update({ retention_days: v })} unit={t("jours")} /></Setting>
      </Card>
      <Card title={t("Graphiques par programme")} icon={<Cpu size={16} />}>
        <Setting title={t("Nommer un programme à partir de")} desc={t("Dès qu'il atteint ce niveau, il a sa couleur dans le graphique. En dessous, il retourne dans « Tout le reste ».")}><RangeField value={s.cpu.chart_pct} min={1} max={10} def={2} onChange={(v) => cp({ chart_pct: v })} unit="%" /></Setting>
      </Card>
      <Card title={t("Processeur occupé en arrière-plan")} icon={<Cpu size={16} />}>
        <Setting title={t("Signaler à partir de")} desc={t("Part de tout le processeur, pour une app sans fenêtre.")}><RangeField value={s.cpu.hog_pct} min={1} max={50} def={5} onChange={(v) => cp({ hog_pct: v })} unit="%" /></Setting>
        <Setting title={t("Pendant au moins")}><RangeField value={s.cpu.hog_minutes} min={1} max={60} def={10} onChange={(v) => cp({ hog_minutes: v })} unit="min" /></Setting>
        {s.cpu.hog_ignored.map((n) => (
          <Setting key={n} title={n} desc={t("Jamais signalée")}><button className="btn sm" onClick={() => cp({ hog_ignored: s.cpu.hog_ignored.filter((x) => x !== n) })}>{t("Signaler à nouveau")}</button></Setting>
        ))}
      </Card></>
    )],
    ["modules", t("Modules"), t("Ce qu'Atlas mesure."), <Cpu size={17} />, (
      <Card>
        <Setting title={t("Mémoire et processeur Windows")}><Switch checked={s.modules.ram_windows} onChange={(v) => mod({ ram_windows: v })} /></Setting>
        <Setting title={t("Mémoire WSL")}><Switch checked={s.modules.ram_wsl} onChange={(v) => mod({ ram_wsl: v })} /></Setting>
        <Setting title={t("Docker (conteneurs, images, volumes)")}><Switch checked={s.modules.docker} onChange={(v) => mod({ docker: v })} /></Setting>
        <Setting title={t("Stockage (volumes, disques virtuels, analyses)")}><Switch checked={s.modules.storage} onChange={(v) => mod({ storage: v })} /></Setting>
        <Setting title={t("Programmes installés (dernière utilisation, désinstallation)")}><Switch checked={s.modules.programs} onChange={(v) => mod({ programs: v })} /></Setting>
      </Card>
    )],
    ["storage", t("Stockage"), t("Analyses de disque et suggestions de nettoyage masquées."), <HardDrive size={17} />, (<>
      <Card title={t("Analyses de disque")} icon={<HardDrive size={16} />}>
        {volumes.map((v) => (
          <Setting key={v.mount} title={v.mount} desc={v.label}>
            <PillMenu field width={160} label={v.mount} value={s.scan_modes[v.mount] ?? "manual"} onChange={(m) => update({ scan_modes: { ...s.scan_modes, [v.mount]: m } })} options={[
              { value: "manual", label: t("Manuelle") },
              { value: "scheduled", label: t("Planifiée") },
              { value: "off", label: t("Désactivée") },
            ]} />
          </Setting>
        ))}
        <Setting title={t("Analyser tous les disques maintenant")} desc={t("Lance l'analyse de chaque volume dont l'analyse n'est pas désactivée.")}>
          <button className="btn" onClick={() => {
            const l = volumes.filter((v) => (s.scan_modes[v.mount] ?? "manual") !== "off");
            l.forEach((v) => call("scan", { target: v.mount }));
            toast(l.length > 0, l.length ? t("{n} analyses lancées", { n: l.length }) : t("Aucun volume à analyser"));
          }}><ScanSearch size={15} />{t("Tout analyser")}</button>
        </Setting>
        <Setting title={t("Fréquence des analyses planifiées")}><RangeField value={s.scan_every_hours} min={1} max={168} def={24} onChange={(v) => update({ scan_every_hours: v })} unit="h" /></Setting>
        <div className="setting" style={{ display: "block" }}>
          <div className="txt"><b>{t("Dossiers exclus")}</b><small>{t("un chemin par ligne")}</small></div>
          <textarea className="input" rows={4} style={{ width: "100%", marginTop: 8 }} value={excl} onChange={(e) => setExcl(e.target.value)}
            onBlur={() => update({ exclusions: excl.split("\n").map((x) => x.trim()).filter(Boolean) })} />
        </div>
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
    </>)],
    ["programs", t("Programmes"), t("Affichage, sécurité de la désinstallation, suggestions et extras de la page Programmes."), <AppWindow size={17} />, (<>
      <Card title={t("Affichage et sécurité")} icon={<ShieldAlert size={16} />}>
        <Setting title={t("Afficher les mises à jour et composants système")} desc={t("Masqués par défaut : ils ne se désinstallent pas seuls.")}><Switch checked={s.programs.show_system} onChange={(v) => pr({ show_system: v })} /></Setting>
        <Setting title={t("Autoriser la désinstallation des composants critiques")} desc={t("Système, pilotes, WSL avec des distributions, WebView2. Les avertissements restent affichés.")}><Switch checked={s.programs.allow_critical} onChange={(v) => pr({ allow_critical: v })} /></Setting>
        <Setting title={t("Alerte « utilisé récemment » en dessous de")}><RangeField value={s.programs.recent_days} min={1} max={60} def={7} onChange={(v) => pr({ recent_days: v })} unit={t("jours")} /></Setting>
        <Setting title={t("Lire le Prefetch de Windows")} desc={t("Dernière exécution plus complète ; demande les droits administrateur à chaque lecture.")}><Switch checked={s.programs.prefetch} onChange={(v) => pr({ prefetch: v })} /></Setting>
      </Card>
      <Card title={t("Désinstallation")} icon={<PackageX size={16} />}>
        <Setting title={t("Silencieuse quand c'est possible")} desc={t("Sinon, le désinstalleur de l'éditeur s'ouvre et vous guide (recommandé).")}><Switch checked={s.programs.quiet} onChange={(v) => pr({ quiet: v })} /></Setting>
        <Setting title={t("Point de restauration avant une désinstallation groupée")} desc={t("Windows en crée au plus un par 24 h.")}><Switch checked={s.programs.restore_point} onChange={(v) => pr({ restore_point: v })} /></Setting>
        <Setting title={t("Proposer de mettre les restes à la Corbeille")} desc={t("Dossiers d'installation et AppData restés après la désinstallation.")}><Switch checked={s.programs.leftovers} onChange={(v) => pr({ leftovers: v })} /></Setting>
      </Card>
      <Card title={t("Suggestions de nettoyage")} icon={<BrushCleaning size={16} />}>
        <Setting title={t("Proposer les programmes inutilisés")} desc={t("Dans Nettoyage, groupe Avancé. Jamais les composants partagés ni ceux dont d'autres dépendent.")}><Switch checked={s.programs.candidates} onChange={(v) => pr({ candidates: v })} /></Setting>
        <Setting title={t("Inutilisé depuis")}><RangeField value={s.programs.idle_days} min={7} max={365} def={90} onChange={(v) => pr({ idle_days: v })} unit={t("jours")} /></Setting>
        <Setting title={t("Taille minimale")}><RangeField value={s.programs.min_size_gb} min={0.1} max={20} step={0.1} def={1} onChange={(v) => pr({ min_size_gb: Math.round(v * 10) / 10 })} unit={t("Go")} /></Setting>
      </Card>
      <Card title={t("Extras")} icon={<Wrench size={16} />}>
        <Setting title={t("Toolchains en plusieurs versions")} desc={t("JDK, SDK .NET, Python, Node.js, Unity, Visual Studio, SDK Android.")}><Switch checked={s.programs.toolchains} onChange={(v) => pr({ toolchains: v })} /></Setting>
        <Setting title={t("Envoyer la liste des programmes à l'IA")} desc={t("Noms, tailles, dates : l'assistant peut recommander quoi désinstaller, jamais le faire.")}><Switch checked={s.programs.ai} onChange={(v) => pr({ ai: v })} /></Setting>
        <Setting title={t("Mises à jour avec winget")}><Switch checked={s.programs.winget} onChange={(v) => pr({ winget: v })} /></Setting>
        <Setting title={t("Vérification des mises à jour")} desc={t("Auto : au lancement d'Atlas, puis toutes les 6 h.")}>
          <Seg value={s.programs.winget_every} onChange={(v) => pr({ winget_every: v })} options={[["manual", t("Manuelle")], ["auto", t("Auto")], ["daily", t("Quotidienne")], ["weekly", t("Hebdomadaire")]]} />
        </Setting>
      </Card>
    </>)],
    ["alerts", t("Alertes"), t("Notifications Windows quand un seuil est dépassé."), <Bell size={17} />, (
      <Card>
        <Setting title={t("Notifications")}><Switch checked={s.alerts.enabled} onChange={(v) => al({ enabled: v })} /></Setting>
        <Setting title={t("WSL au-dessus de")}><RangeField value={s.alerts.wsl_total_gb} min={1} max={64} def={10} onChange={(v) => al({ wsl_total_gb: v })} unit={t("Go")} /></Setting>
        <Setting title={t("dont cache au-dessus de")}><RangeField value={s.alerts.wsl_cache_gb} min={0} max={64} def={8} onChange={(v) => al({ wsl_cache_gb: v })} unit={t("Go")} /></Setting>
        <Setting title={t("Espace libre sous")}><RangeField value={s.alerts.disk_free_pct} min={1} max={50} def={15} onChange={(v) => al({ disk_free_pct: v })} unit="%" /></Setting>
        <Setting title={t("Disque virtuel gonflé de plus de")}><RangeField value={s.alerts.vhdx_bloat_gb} min={1} max={200} def={20} onChange={(v) => al({ vhdx_bloat_gb: v })} unit={t("Go")} /></Setting>
      </Card>
    )],
    ["auto", t("Tâches automatiques"), t("Atlas agit ou vous prévient tout seul quand le PC sature."), <Zap size={17} />, <RulesCard />],
    ["ai", t("Assistant IA"), t("Fournisseur, modèle, consommation et droits accordés au panneau IA."), <Sparkles size={17} />, (<>
      <AiProviderCard />
      <AiUsageCard />
      <AiRightsCard />
    </>)],
    ["integration", t("Intégration"), t("Connecter Atlas à Claude Code et aux autres agents de code."), <Plug size={17} />, <McpCard />],
    ["logs", t("Journal"), t("Erreurs et actions récentes, à joindre à un rapport de bug."), <ScrollText size={17} />, <LogsCard />],
    ["updates", t("Mises à jour"), t("Version installée et mises à jour automatiques."), <Download size={17} />, (
      <Card>
        <Setting title={upd ? t("Version {v} disponible", { v: upd.version }) : upd === null ? t("Vous avez la dernière version.") : t("Rechercher une mise à jour")}>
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
    )],
  ];
  const cur = sections.find((x) => x[0] === tab) ?? sections[0];

  return (
    <div className="page">
      <div className="page-head"><div><h1>{t("Paramètres")}</h1></div></div>
      <div className="settings-layout">
        <nav className="settings-nav">
          {sections.map(([id, label, , icon]) => (
            <button key={id} className={`nav ${id === cur[0] ? "active" : ""}`} aria-current={id === cur[0] ? "page" : undefined} onClick={() => { location.hash = id; }}>{icon}{label}</button>
          ))}
        </nav>
        <div className="settings-body" key={cur[0]}>
          <div className="settings-head"><h2>{cur[1]}</h2><p>{cur[2]}</p></div>
          <div className="stack">{cur[4]}</div>
        </div>
      </div>
    </div>
  );
}
