import { ReactNode, useEffect, useMemo, useState } from "react";
import { AppWindow, Box, BrushCleaning, Cpu, Copy, ChevronRight, Clock, Cog, Database, EyeOff, FolderX, HardDrive, History, Image, Layers, MemoryStick, Scissors, ShieldAlert, ShieldCheck, Sparkles, Wrench, X, Turtle } from "lucide-react";
import { Action, ago, bytes, call, Candidate, Cleanup, duration } from "../api";
import { useSettings } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Seg, Stat, useRunner } from "../ui";
import { useCandidates } from "./Overview";
import { useUninstall } from "./Programs";

export const KIND: Record<string, [string, ReactNode]> = {
  wsl_cache: ["Cache WSL", <MemoryStick size={17} />],
  service: ["Service inactif", <Cog size={17} />],
  container: ["Conteneur inactif", <Box size={17} />],
  container_stopped: ["Conteneur arrêté", <Box size={17} />],
  image: ["Image inutilisée", <Image size={17} />],
  volume: ["Volume orphelin", <Database size={17} />],
  build_cache: ["Cache de build", <Layers size={17} />],
  vhdx: ["Disque virtuel gonflé", <HardDrive size={17} />],
  dev_cache: ["Cache de dev", <FolderX size={17} />],
  win_cache: ["Cache de dev Windows", <FolderX size={17} />],
  duplicate: ["Doublon", <Copy size={17} />],
  win_app: ["App Windows inactive", <AppWindow size={17} />],
  win_close: ["Fermer l'app", <X size={17} />],
  win_kill: ["Forcer l'arrêt", <X size={17} />],
  priority_first: ["Passer en premier", <ShieldCheck size={17} />],
  priority_slow: ["Ralentir si le processeur sature", <Turtle size={17} />],
  priority_normal: ["Priorité normale", <Cpu size={17} />],
  wsl_proc: ["Processus WSL", <Cpu size={17} />],
  program: ["Programme inutilisé", <AppWindow size={17} />],
  android_sdk: ["SDK Android", <FolderX size={17} />],
};

// age comes from the creation date, not from observed inactivity
const CREATED = ["image", "volume"];

/** Button label + confirmation for an action. */
export function useActionRunner() {
  const t = useT();
  const { run, busy } = useRunner();
  const uninstall = useUninstall();
  /** Runs an action without asking (batch cleanup confirms once for all). */
  const perform = (a: Action): Promise<unknown> =>
    a.type === "drop_caches" ? call("drop_caches", { level: 3 })
    : a.type === "docker" ? call("docker_action", { engine: a.engine, kind: a.kind, id: a.id, op: a.op })
    : a.type === "systemctl" ? call("systemctl", { distro: a.distro, unit: a.unit, action: a.action })
    : a.type === "sparse" ? call("set_sparse", { distro: a.distro, on: true })
    : a.type === "compact" ? call("compact_vhdx", { path: a.path })
    : a.type === "trash" ? call("trash_path", { path: a.path })
    : a.type === "fstrim" ? call("fstrim", { distro: a.distro })
    : a.type === "win_kill" ? call("kill_windows", { name: a.name })
    : a.type === "kill" ? call("kill_process", { distro: a.distro, pid: a.pid, force: false })
    : a.type === "uninstall" ? call("program_uninstall", { key: a.key })
    : call("clean_path", { distro: a.distro, path: a.path });
  const exec = (key: string, a: Action, label: string, onDone?: () => void) => {
    const mk = (title: string, body: string, danger = true, steps?: string[]) => ({ title, body, danger, steps });
    switch (a.type) {
      case "drop_caches":
        return run(key, () => call("drop_caches", { level: 3 }), {
          confirm: mk(t("Vider le cache WSL ?"), t("Linux libère le cache disque de la VM. Rien n'est arrêté ; les prochains accès disque seront un peu plus lents le temps que le cache se reconstruise."), false),
          done: () => { onDone?.(); return t("Cache vidé"); },
        });
      case "docker": {
        const body =
          a.kind === "volume" ? t("Les données de ce volume seront perdues définitivement.")
          : a.kind === "build_cache" ? t("Les prochains builds Docker seront plus lents le temps de reconstruire le cache.")
          : a.op === "remove" ? t("Cette suppression est définitive.") : "";
        const title = a.kind === "build_cache" ? t("Vider le cache de build ?") : a.op === "stop" ? t("Arrêter {name} ?", { name: label }) : t("Supprimer {name} ?", { name: label });
        return run(key, () => call("docker_action", { engine: a.engine, kind: a.kind, id: a.id, op: a.op }), {
          confirm: mk(title, body, a.op !== "stop"), done: () => { onDone?.(); },
        });
      }
      case "systemctl":
        return run(key, () => call("systemctl", { distro: a.distro, unit: a.unit, action: a.action }), {
          confirm: mk(t("Arrêter le service {name} ?", { name: a.unit }), t("Le service s'arrête maintenant ; il redémarrera au prochain lancement de la distribution s'il est activé."), false),
          done: () => { onDone?.(); },
        });
      case "sparse":
        return run(key, () => call("set_sparse", { distro: a.distro, on: true }), {
          confirm: mk(t("Activer le mode sparse pour {name} ?", { name: a.distro }), t("La distribution sera arrêtée, puis son disque virtuel rendra automatiquement la place libérée à Windows. Aucun droit administrateur nécessaire."), false),
          done: () => { onDone?.(); },
        });
      case "compact":
        return run(key, () => call<{ before: number; after: number }>("compact_vhdx", { path: a.path }), {
          confirm: { title: t("Compacter {name} ?", { name: label }), body: t("Étapes :"), danger: true,
            steps: [t("WSL est entièrement arrêté (wsl --shutdown)"), t("Windows demande les droits administrateur (UAC)"), t("diskpart compacte le disque virtuel (quelques minutes)"), t("Quittez Docker Desktop avant si ce disque lui appartient.")] },
          done: (r) => { onDone?.(); return t("Gain : {n}", { n: bytes(r.before - r.after) }); },
        });
      case "clean":
        return run(key, () => call<number>("clean_path", { distro: a.distro, path: a.path }), {
          confirm: mk(t("Nettoyer {name} ?", { name: a.path }), t("Le dossier est supprimé. Il se recrée au prochain npm install / cargo build / pip install.")),
          done: (n) => { onDone?.(); return t("Libéré : {n}", { n: bytes(n) }); },
        });
      case "trash":
        return run(key, () => call("trash_path", { path: a.path }), {
          confirm: mk(t("Envoyer {name} à la Corbeille ?", { name: a.path }), t("La place n'est rendue qu'une fois la Corbeille vidée.")),
          done: () => { onDone?.(); },
        });
      case "win_kill":
        return run(key, () => call<number>("kill_windows", { name: a.name }), {
          confirm: mk(t("Fermer {name} ?", { name: a.name }), t("Tous les processus de l'application sont arrêtés immédiatement : le travail non enregistré est perdu.")),
          done: (n) => { onDone?.(); return t("{n} processus arrêté(s)", { n }); },
        });
      case "kill":
        return run(key, () => call("kill_process", { distro: a.distro, pid: a.pid, force: false }), {
          confirm: mk(t("Tuer le processus {pid} ?", { pid: `${a.pid} (${label})` }), t("Le processus reçoit SIGTERM et peut perdre son travail non sauvegardé.")),
          done: () => { onDone?.(); },
        });
      case "fstrim":
        return run(key, () => call("fstrim", { distro: a.distro }), { done: () => { onDone?.(); } });
      case "uninstall":
        // full warnings of the Programs page; the gain is logged by the backend
        return uninstall.fromKey(a.key, () => onDone?.());
    }
  };
  const buttonLabel = (a: Action) =>
    a.type === "drop_caches" ? t("Vider le cache")
    : a.type === "docker" ? (a.op === "stop" ? t("Arrêter") : a.op === "prune" ? t("Nettoyer") : t("Supprimer"))
    : a.type === "systemctl" ? t("Arrêter")
    : a.type === "sparse" ? t("Activer sparse")
    : a.type === "compact" ? t("Compacter")
    : a.type === "trash" ? t("Corbeille")
    : a.type === "win_kill" ? t("Fermer")
    : a.type === "kill" ? t("Tuer")
    : a.type === "uninstall" ? t("Désinstaller")
    : t("Nettoyer");
  return { exec, perform, busy, buttonLabel };
}

type Risk = "safe" | "check" | "advanced";
/** Safe: comes back on its own or is reversible. Check: deletes something you might want. Advanced: system-level. */
const RISK: Record<string, Risk> = {
  wsl_cache: "safe", build_cache: "safe", dev_cache: "safe", container: "safe",
  image: "check", volume: "check", container_stopped: "check",
  vhdx: "advanced", service: "advanced", win_app: "advanced", wsl_proc: "advanced", program: "advanced",
};
const riskOf = (c: Candidate): Risk => RISK[c.kind] ?? "check";

/** What it is · why it is suggested · what you lose. */
const WHY: Record<string, [string, string, string]> = {
  wsl_cache: ["Fichiers lus récemment que Linux garde en RAM pour aller plus vite.", "WSL ne rend pas cette mémoire à Windows tout seul.", "Rien : les prochains accès disque sont un peu plus lents, le temps de recharger."],
  build_cache: ["Étapes de build Docker gardées pour accélérer les prochains builds.", "Il grossit à chaque build et n'est jamais vidé automatiquement.", "Le prochain docker build repart de zéro, il sera plus long."],
  dev_cache: ["Dépendances téléchargées (node_modules, target/, .venv, caches npm/pip…).", "Le dossier n'a pas été modifié depuis plus de 30 jours.", "Rien de définitif : npm install, cargo build ou pip install le recrée."],
  container: ["Conteneur Docker qui tourne mais ne fait rien.", "Aucune activité CPU ou réseau observée depuis un moment ; il garde sa RAM.", "Le service qu'il fournit s'arrête ; docker start le relance."],
  image: ["Image Docker qu'aucun conteneur n'utilise.", "Elle occupe le disque virtuel de Docker sans servir.", "Il faudra la retélécharger ou la reconstruire si vous en avez besoin."],
  volume: ["Volume Docker qui n'est rattaché à aucun conteneur.", "Souvent un reste d'un ancien projet ou d'un docker compose down.", "Ses données (base de données, fichiers) sont perdues définitivement."],
  container_stopped: ["Conteneur arrêté qui garde sa couche de fichiers.", "Il est arrêté depuis longtemps.", "Les fichiers modifiés dans le conteneur sont perdus ; l'image reste."],
  vhdx: ["Disque virtuel WSL ou Docker qui ne rend pas la place libérée à Windows.", "Il occupe plus sur le disque Windows que ce qu'il contient.", "Rien : la distribution est arrêtée pendant l'opération."],
  win_app: ["Application Windows ouverte, souvent en arrière-plan (lanceur, outil de mise à jour, icône de la barre des tâches).", "Elle garde sa RAM sans avoir utilisé le processeur depuis plus d'un jour.", "L'application se ferme ; le travail non enregistré est perdu. Elle peut se relancer au prochain démarrage."],
  program: ["Programme Windows installé, volumineux.", "Personne ne l'a lancé depuis longtemps (seuils réglables dans Paramètres › Programmes).", "Il faudra le réinstaller pour s'en resservir ; ses réglages peuvent être perdus."],
  service: ["Service systemd d'une distribution qui tourne en permanence.", "Il consomme de la RAM sans activité observée.", "Le service s'arrête jusqu'au prochain démarrage de la distribution."],
};

const GROUPS: { risk: Risk; title: string; sub: string; icon: ReactNode; batch: boolean }[] = [
  { risk: "safe", title: "Sans risque", sub: "Se recrée tout seul ou se relance en un clic.", icon: <ShieldCheck size={16} />, batch: true },
  { risk: "check", title: "À vérifier", sub: "Supprime des éléments Docker : regardez la liste avant.", icon: <ShieldAlert size={16} />, batch: true },
  { risk: "advanced", title: "Avancé", sub: "Agit sur les disques virtuels, les services ou les programmes : un élément à la fois.", icon: <Wrench size={16} />, batch: false },
];

export function CandidateRow({ c, onDone, checked, onCheck }: { c: Candidate; onDone: () => void; checked?: boolean; onCheck?: (v: boolean) => void }) {
  const t = useT();
  const { exec, busy, buttonLabel } = useActionRunner();
  const { settings, update } = useSettings();
  const [open, setOpen] = useState(false);
  const [label, icon] = KIND[c.kind] ?? [c.kind, <Scissors size={17} />];
  const danger = c.action.type !== "drop_caches" && c.action.type !== "sparse" && !(c.action.type === "docker" && c.action.op === "stop");
  const why = WHY[c.kind];
  const done = () => { if (c.action.type !== "uninstall") call("log_cleanup", { kind: c.kind, label: c.label, gain: c.gain }); onDone(); };
  return (
    <div className={`cl-row ${open ? "open" : ""}`}>
      <div className="li">
        {onCheck && <input type="checkbox" checked={!!checked} onChange={(e) => onCheck(e.target.checked)} aria-label={c.label} />}
        <div className={`ic ${c.resource}`}>{icon}</div>
        <div className="grow" style={{ minWidth: 0 }}>
          <div className="name ellipsis" title={c.label}>{c.label}</div>
          <div className="sub">
            <span style={{ flex: "none" }}>{t(label)}</span>
            {c.detail && <span className="ellipsis">· {c.detail}</span>}
            {c.idle_secs != null && c.idle_secs > 86400 && (
              <span className="badge warn" style={{ flex: "none" }}><Clock size={11} />
                {CREATED.includes(c.kind) ? t("créé il y a {t}", { t: duration(c.idle_secs) }) : t("inactif depuis {t}", { t: duration(c.idle_secs) })}
              </span>
            )}
          </div>
        </div>
        <span className="badge">{c.resource === "ram" ? "RAM" : t("Disque")}</span>
        <div className="gain">{bytes(c.gain)}</div>
        {why && <button className="btn ghost sm icon" title={t("Pourquoi ?")} aria-expanded={open} onClick={() => setOpen(!open)}><ChevronRight size={15} className={`chev ${open ? "open" : ""}`} /></button>}
        <button className="btn ghost sm icon" title={t("Ne plus proposer")} onClick={() => update({ ignored: [...settings.ignored, c.id] }).then(onDone)}><EyeOff size={14} /></button>
        <button className={`btn sm ${danger ? "danger" : ""}`} disabled={busy === c.id} onClick={() => exec(c.id, c.action, c.label, done)}>
          <BusyIcon on={busy === c.id} icon={null} />{buttonLabel(c.action)}
        </button>
      </div>
      {open && why && (
        <div className="cl-why">
          <div><b>{t("C'est quoi")}</b>{t(why[0])}</div>
          <div><b>{t("Pourquoi c'est proposé")}</b>{t(why[1])}</div>
          <div><b>{t("Ce que vous perdez")}</b>{t(why[2])}</div>
        </div>
      )}
    </div>
  );
}


/** Cleans several suggestions after one confirmation that lists them. */
function useBatch(reload: () => void) {
  const t = useT();
  const { run, busy } = useRunner();
  const { perform } = useActionRunner();
  const batch = (key: string, list: Candidate[], safe: boolean) => {
    const gain = list.reduce((a, c) => a + c.gain, 0);
    return run(key, async () => {
      let freed = 0, failed = 0;
      for (const c of list) {
        try { await perform(c.action); freed += c.gain; await call("log_cleanup", { kind: c.kind, label: c.label, gain: c.gain }); }
        catch { failed++; }
      }
      if (failed === list.length) throw new Error(t("aucun élément n'a pu être nettoyé"));
      return { freed, failed };
    }, {
      confirm: {
        title: t("Libérer {n} éléments ?", { n: list.length }), danger: !safe, confirm: t("Libérer {n}", { n: bytes(gain) }),
        body: safe ? t("Tout se recrée ou se relance ensuite.") : t("Les éléments Docker supprimés ne peuvent pas être restaurés."),
        steps: list.slice(0, 8).map((c) => `${c.label} — ${bytes(c.gain)}`).concat(list.length > 8 ? [t("… et {n} autres", { n: list.length - 8 })] : []),
      },
      done: (r) => { reload(); return r.failed ? t("Libéré {n} · {f} échec(s)", { n: bytes(r.freed), f: r.failed }) : t("Libéré {n}", { n: bytes(r.freed) }); },
    });
  };
  return { batch, busy };
}

function Group({ g, items, reload }: { g: (typeof GROUPS)[number]; items: Candidate[]; reload: () => void }) {
  const t = useT();
  const { batch: runBatch, busy } = useBatch(reload);
  // safe items start selected, the others are opt-in
  const [sel, setSel] = useState<Set<string>>(() => new Set(g.risk === "safe" ? items.map((c) => c.id) : []));
  useEffect(() => { setSel((s) => new Set([...s].filter((id) => items.some((c) => c.id === id)))); }, [items]);
  const chosen = items.filter((c) => sel.has(c.id));
  const gain = chosen.reduce((a, c) => a + c.gain, 0);
  const total = items.reduce((a, c) => a + c.gain, 0);
  const all = items.length > 0 && chosen.length === items.length;
  const [more, setMore] = useState(false);
  const PAGE = 8;
  const shown = more ? items : items.slice(0, PAGE);
  const toggle = (id: string, v: boolean) => setSel((s) => { const n = new Set(s); if (v) n.add(id); else n.delete(id); return n; });
  const fill = total ? Math.max(chosen.length ? 4 : 0, (gain / total) * 100) : 0;
  const batch = () => runBatch(`batch-${g.risk}`, chosen, g.risk === "safe");
  return (
    <Card className={`cl-group ${g.risk}`} icon={g.icon} title={<>{t(g.title)} <span className="cl-count">{items.length}</span></>} sub={t(g.sub)}
      right={
        <div className="row" style={{ gap: 10 }}>
          {g.batch ? (
            <button className={`cl-btn ${g.risk}`} disabled={!chosen.length || busy === `batch-${g.risk}`} onClick={batch}
              title={t("{a} sélectionnés sur {b}", { a: bytes(gain), b: bytes(total) })}>
              <i style={{ width: `${fill}%` }} />
              {/* same label twice: dark on the empty part, white clipped to the filled part */}
              {[false, true].map((on) => (
                <span key={String(on)} className={on ? "on" : ""} aria-hidden={on} style={on ? { clipPath: `inset(0 ${100 - fill}% 0 0)` } : undefined}>
                  <BusyIcon on={busy === `batch-${g.risk}`} icon={<BrushCleaning size={14} />} />
                  {chosen.length ? <>{t("Libérer")} <b>{bytes(gain)}</b></> : t("Rien de sélectionné")}
                  <small>{t("sur {n}", { n: bytes(total) })}</small>
                </span>
              ))}
            </button>
          ) : (
            <div className="cl-gauge-txt"><b>{bytes(total)}</b><span>{t("au total")}</span></div>
          )}
        </div>
      }>
      {g.batch && items.length > 1 && (
        <label className="cl-all"><input type="checkbox" checked={all} ref={(el) => { if (el) el.indeterminate = chosen.length > 0 && !all; }} onChange={(e) => setSel(new Set(e.target.checked ? items.map((c) => c.id) : []))} />
          {t("Tout sélectionner")} <span className="muted">· {chosen.length}/{items.length}</span></label>
      )}
      <div className="list">
        {shown.map((c) => <CandidateRow key={c.id} c={c} onDone={reload} checked={sel.has(c.id)} onCheck={g.batch ? (v) => toggle(c.id, v) : undefined} />)}
      </div>
      {items.length > PAGE && (
        <button className="btn ghost sm cl-more" onClick={() => setMore(!more)}>
          <ChevronRight size={14} className={`chev ${more ? "open" : ""}`} />
          {more ? t("Réduire") : t("Afficher les {n} autres · {g}", { n: items.length - PAGE, g: bytes(items.slice(PAGE).reduce((a, c) => a + c.gain, 0)) })}
        </button>
      )}
    </Card>
  );
}

export default function Candidates() {
  const t = useT();
  const { items, observed, reload } = useCandidates();
  const [filter, setFilter] = useState<"all" | "ram" | "disk">("all");
  const [log, setLog] = useState<Cleanup[]>([]);
  const loadLog = () => call<Cleanup[]>("cleanups", { secs: 90 * 86400 }).then(setLog);
  useEffect(() => { loadLog(); }, [items]);
  const list = useMemo(() => (items ?? []).filter((c) => filter === "all" || c.resource === filter), [items, filter]);
  const sum = (l: Candidate[]) => l.reduce((a, c) => a + c.gain, 0);
  const safe = list.filter((c) => riskOf(c) === "safe");
  const { batch, busy } = useBatch(reload);
  const month = log.filter((c) => c.ts > Date.now() / 1000 - 30 * 86400).reduce((a, c) => a + c.gain, 0);
  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Nettoyage")}</h1>
          <p>{t("Ce qu'Atlas a repéré comme prenant de la place sans servir, classé du plus sûr au plus délicat.")}</p>
        </div>
        <div className="actions">
          <Seg value={filter} onChange={setFilter} options={[["all", t("Tout")], ["ram", "RAM"], ["disk", t("Disque")]]} />
        </div>
      </div>

      <div className="grid g4">
        <Stat label={t("Libérable")} icon={<Sparkles size={15} />} value={items ? sum(list) : undefined} hint={t("{n} suggestions", { n: list.length })} />
        <Stat label="RAM" icon={<MemoryStick size={15} />} value={items ? sum(list.filter((c) => c.resource === "ram")) : undefined} hint={t("caches, conteneurs, services")} />
        <Stat label={t("Libéré ce mois-ci")} icon={<History size={15} />} value={month} hint={t("{n} nettoyages", { n: log.filter((c) => c.ts > Date.now() / 1000 - 30 * 86400).length })} />
        <Stat hero label={t("Nettoyer sans risque")} icon={<BusyIcon on={busy === "hero"} icon={<ShieldCheck size={15} />} />} value={items ? sum(safe) : undefined}
          hint={safe.length ? t("{n} éléments · cliquer pour tout libérer", { n: safe.length }) : t("rien à nettoyer")}
          onClick={() => batch("hero", safe, true)} disabled={!safe.length || busy === "hero"} />
      </div>

      {observed < 86400 && (
        <div className="note acc mt">
          <Clock size={16} style={{ flex: "none" }} />
          {t("Observation depuis {t} : l'inactivité des services et conteneurs apparaît après 24 h d'historique.", { t: duration(observed) })}
        </div>
      )}

      {!items && <div className="skeleton mt" style={{ height: 200 }} />}
      {items && list.length === 0 && <Card className="mt"><Empty icon={<Sparkles size={24} />} title={t("Rien à nettoyer")}>{t("Tout est propre pour l'instant.")}</Empty></Card>}
      {GROUPS.map((g) => {
        const gi = list.filter((c) => riskOf(c) === g.risk);
        return gi.length ? <div className="mt" key={g.risk}><Group g={g} items={gi} reload={reload} /></div> : null;
      })}

      {log.length > 0 && (
        <Card className="mt" title={t("Historique des nettoyages")} sub={t("90 derniers jours · gains estimés au moment du nettoyage")} icon={<History size={16} />}>
          <div className="list">
            {log.slice(0, 15).map((c, i) => (
              <div className="li" key={i} style={{ padding: "8px 2px" }}>
                <span className="muted" style={{ minWidth: 110 }}>{t("il y a {t}", { t: ago(c.ts) })}</span>
                <span className="grow ellipsis name" title={c.label}>{c.label}</span>
                <span className="muted">{t(KIND[c.kind]?.[0] ?? c.kind)}</span>
                {c.source !== "app" && <span className="badge acc">{c.source === "mcp" ? "MCP" : t("IA")}</span>}
                <span className="num" style={{ minWidth: 80, textAlign: "right" }}>{bytes(c.gain)}</span>
              </div>
            ))}
          </div>
        </Card>
      )}
    </div>
  );
}
