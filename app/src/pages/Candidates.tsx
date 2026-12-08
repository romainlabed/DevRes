import { ReactNode, useState } from "react";
import { Box, Clock, Cog, Database, FolderX, HardDrive, Image, Layers, MemoryStick, Scissors, Sparkles } from "lucide-react";
import { Action, bytes, call, Candidate, duration } from "../api";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Seg, useRunner } from "../ui";
import { useCandidates } from "./Overview";

const KIND: Record<string, [string, ReactNode]> = {
  wsl_cache: ["Cache WSL", <MemoryStick size={17} />],
  service: ["Service inactif", <Cog size={17} />],
  container: ["Conteneur inactif", <Box size={17} />],
  container_stopped: ["Conteneur arrêté", <Box size={17} />],
  image: ["Image inutilisée", <Image size={17} />],
  volume: ["Volume orphelin", <Database size={17} />],
  build_cache: ["Cache de build", <Layers size={17} />],
  vhdx: ["Disque virtuel gonflé", <HardDrive size={17} />],
  dev_cache: ["Cache de dev", <FolderX size={17} />],
};

// age comes from the creation date, not from observed inactivity
const CREATED = ["image", "volume"];

/** Button label + confirmation for an action. */
export function useActionRunner() {
  const t = useT();
  const { run, busy } = useRunner();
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
    }
  };
  const buttonLabel = (a: Action) =>
    a.type === "drop_caches" ? t("Vider le cache")
    : a.type === "docker" ? (a.op === "stop" ? t("Arrêter") : a.op === "prune" ? t("Nettoyer") : t("Supprimer"))
    : a.type === "systemctl" ? t("Arrêter")
    : a.type === "sparse" ? t("Activer sparse")
    : a.type === "compact" ? t("Compacter")
    : t("Nettoyer");
  return { exec, busy, buttonLabel };
}

export function CandidateRow({ c, onDone }: { c: Candidate; onDone: () => void }) {
  const t = useT();
  const { exec, busy, buttonLabel } = useActionRunner();
  const [label, icon] = KIND[c.kind] ?? [c.kind, <Scissors size={17} />];
  const danger = c.action.type !== "drop_caches" && c.action.type !== "sparse" && !(c.action.type === "docker" && c.action.op === "stop");
  return (
    <div className="li">
      <div className={`ic ${c.resource}`}>{icon}</div>
      <div className="grow">
        <div className="name ellipsis" title={c.label}>{c.label}</div>
        <div className="sub">
          <span style={{ flex: "none" }}>{t(label)}</span>
          {c.detail && <span>· {c.detail}</span>}
          {c.idle_secs != null && c.idle_secs > 86400 && (
            <span className="badge warn" style={{ flex: "none" }}><Clock size={11} />
              {CREATED.includes(c.kind) ? t("créé il y a {t}", { t: duration(c.idle_secs) }) : t("inactif depuis {t}", { t: duration(c.idle_secs) })}
            </span>
          )}
        </div>
      </div>
      <span className="badge">{c.resource === "ram" ? "RAM" : t("Disque")}</span>
      <div className="gain">{bytes(c.gain)}</div>
      <button className={`btn sm ${danger ? "danger" : ""}`} disabled={busy === c.id} onClick={() => exec(c.id, c.action, c.label, onDone)}>
        <BusyIcon on={busy === c.id} icon={null} />{buttonLabel(c.action)}
      </button>
    </div>
  );
}

export default function Candidates() {
  const t = useT();
  const { items, observed, reload } = useCandidates();
  const [filter, setFilter] = useState<"all" | "ram" | "disk">("all");
  const list = (items ?? []).filter((c) => filter === "all" || c.resource === filter);
  const total = list.reduce((a, c) => a + c.gain, 0);
  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Candidats")}</h1>
          <p>{t("Gain total possible")} : <b>{bytes(total)}</b></p>
        </div>
        <div className="actions">
          <Seg value={filter} onChange={setFilter} options={[["all", t("Tout")], ["ram", "RAM"], ["disk", t("Disque")]]} />
        </div>
      </div>
      {observed < 86400 && (
        <div className="note acc" style={{ marginBottom: 16 }}>
          <Clock size={16} style={{ flex: "none" }} />
          {t("Observation depuis {t} : l'inactivité des services et conteneurs apparaît après 24 h d'historique.", { t: duration(observed) })}
        </div>
      )}
      <Card>
        {!items && <div className="skeleton" style={{ height: 200 }} />}
        {items && list.length === 0 && <Empty icon={<Sparkles size={24} />} title={t("Rien à signaler")}>{t("Aucun candidat pour l'instant.")}</Empty>}
        <div className="list">{list.map((c) => <CandidateRow key={c.id} c={c} onDone={reload} />)}</div>
      </Card>
    </div>
  );
}
