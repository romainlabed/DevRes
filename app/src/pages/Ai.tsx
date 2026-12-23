import { useEffect, useState } from "react";
import { AlertTriangle, Bot, Copy, Eye, EyeOff, Gauge, Plug, RefreshCw, ShieldCheck, ShieldHalf } from "lucide-react";
import { Access, call, Sensitive } from "../api";
import { ACCESS, AgentMark, AgentPickers, AgentProblem, AGENT_IDS, AGENTS, Agents, usedNow, useAccessConfirm, windowName } from "../agents";
import { useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, level, Meter, NumberField, PillMenu, Seg, Setting, Switch, useUi } from "../ui";

/** Agent, model and effort of the assistant, and where it runs (Settings page). */
export function AiAgentCard({ agents }: { agents: Agents }) {
  const t = useT();
  const { settings: { ai }, update } = useSettings();
  const distros = (useSnap()?.wsl.distros ?? []).filter((d) => !d.name.startsWith("docker-desktop"));
  return (
    <Card title={t("Agent et modèle")} icon={<Bot size={16} />} sub={t("Aussi modifiables dans le panneau. La liste des modèles vient de l'agent lui-même.")}
      right={<button className="btn sm" disabled={agents.busy} onClick={agents.refresh}><BusyIcon on={agents.busy} icon={<RefreshCw size={13} />} />{t("Actualiser les modèles")}</button>}>
      <div className="ai-fields"><AgentPickers agents={agents} field /></div>
      {distros.length > 1 && (
        <Setting title={t("Distribution WSL")} desc={t("Celle où l'agent est installé.")}>
          <PillMenu field width={220} label={t("Distribution WSL")} value={ai.distro} onChange={(distro) => update({ ai: { ...ai, distro } })}
            options={[{ value: "", label: distros.find((d) => d.default)?.name ?? t("Par défaut"), hint: t("Par défaut") }, ...distros.filter((d) => !d.default).map((d) => ({ value: d.name, label: d.name }))]} />
        </Setting>
      )}
    </Card>
  );
}

/** Which agents work, and what is left of each subscription. */
export function AiStatusCard({ agents }: { agents: Agents }) {
  const t = useT();
  const { settings: { language } } = useSettings();
  return (
    <Card title={t("État et limites")} icon={<Gauge size={16} />} sub={t("Vos abonnements, lus dans chaque agent. Aucune clé d'API n'est utilisée.")}>
      {agents.error && <AgentProblem agent={AGENT_IDS[0]} error={agents.error} busy={agents.busy} refresh={agents.refresh} />}
      {AGENT_IDS.map((a) => {
        const i = agents.info[a];
        return (
          <div className="ai-state" key={a}>
            <div className="row"><AgentMark agent={a} size={20} /><b className="grow">{AGENTS[a].name}</b>
              {i?.error ? <span className="badge warn">{t("À régler")}</span> : i?.checked_at ? <span className="badge good">{t("Prêt")}</span> : <span className="badge">{t("Pas encore vérifié")}</span>}</div>
            {i?.error ? <AgentProblem agent={a} error={i.error} busy={agents.busy} refresh={agents.refresh} /> : i?.limits?.map((l, k) => (
              <div className="ai-lim" key={k}>
                <span>{l.name ? `${windowName(l, language)} · ${l.name}` : windowName(l, language)}</span>
                <Meter thin parts={[[usedNow(l), level(usedNow(l))]]} total={100} label={t("Limite utilisée")} />
                <b>{usedNow(l)} %</b>
                <small>{l.resets_at && usedNow(l) > 0 ? t("jusqu'au {d}", { d: new Date(l.resets_at * 1000).toLocaleString(language, { weekday: "short", hour: "2-digit", minute: "2-digit" }) }) : ""}</small>
              </div>
            ))}
          </div>
        );
      })}
    </Card>
  );
}

const SENSITIVE: [Sensitive, string, string][] = [
  ["wsl_stop", "Arrêt de WSL", "Compactage d'un disque virtuel ou mode sparse : WSL s'arrête, les sessions en cours sont coupées. Jamais possible via MCP."],
  ["force_kill", "Arrêt forcé d'une app Windows", "L'app est coupée net : le travail non enregistré est perdu. La fermeture normale, elle, laisse l'app demander d'enregistrer."],
  ["docker_volume", "Suppression de volumes Docker", "Bases de données et fichiers de vos projets : perdus définitivement."],
  ["duplicates", "Suppression de doublons", "Une copie de vos fichiers part à la Corbeille."],
];

/** What the assistant may run without asking (Settings page). */
export function AiRightsCard() {
  const t = useT();
  const mayGive = useAccessConfirm();
  const { settings, update } = useSettings();
  const { confirm } = useUi();
  const ai = settings.ai;
  const setConfirm = async (k: Sensitive, v: boolean, label: string) => {
    if (!v && !(await confirm({
      title: t("Ne plus demander pour « {name} » ?", { name: t(label) }), danger: true, confirm: t("Ne plus demander"),
      body: t("En accès automatique, l'agent pourra lancer ces actions sans vous demander. Des données peuvent être perdues définitivement."),
    }))) return;
    await update({ ai: { ...ai, confirm: { ...ai.confirm, [k]: v } } });
  };
  return (
    <Card title={t("Accès de l'agent")} icon={<ShieldHalf size={16} />} sub={t("Au début de chaque conversation. Le panneau permet d'en changer pour la conversation en cours.")}>
      <div className="setting" style={{ display: "block" }}>
        <Seg value={ai.access} onChange={async (v) => { if (v !== ai.access && (await mayGive(v))) update({ ai: { ...ai, access: v } }); }}
          options={(Object.keys(ACCESS) as Access[]).map((k) => [k, <>{ACCESS[k][2]}{t(ACCESS[k][0])}</>])} />
        <p className="muted" style={{ margin: "10px 0 0", fontSize: 12.5, lineHeight: 1.5 }}>{t(ACCESS[ai.access][1])}</p>
      </div>
      <div className="section-sub">{t("Actions d'Atlas à toujours confirmer en automatique")}</div>
      <p className="muted" style={{ margin: "6px 0 10px", fontSize: 12.5, lineHeight: 1.5 }}>{t("Ces réglages ne couvrent que les actions d'Atlas. L'agent peut faire la même chose avec ses propres commandes, selon son accès.")}</p>
      {SENSITIVE.map(([k, label, desc]) => {
        const on = ai.confirm[k] ?? true;
        return (
          <Setting key={k} title={<span className="row" style={{ gap: 6 }}>{t(label)}{!on && <span className="badge bad"><AlertTriangle size={11} />{t("sans confirmation")}</span>}</span>} desc={t(desc)}>
            <Switch checked={on} onChange={(v) => setConfirm(k, v, label)} label={t(label)} />
          </Setting>
        );
      })}
    </Card>
  );
}

type McpInfo = { url: string; token: string; status: string; command: string };

/** Local MCP server for coding agents (Settings page). */
export function McpCard() {
  const t = useT();
  const { settings, update } = useSettings();
  const { toast } = useUi();
  const [info, setInfo] = useState<McpInfo | null>(null);
  const [show, setShow] = useState(false);
  const mcp = settings.mcp;
  const load = () => call<McpInfo>("mcp_info").then(setInfo);
  // the token is created on first use: not before the server is turned on
  useEffect(() => { if (!mcp.enabled) return; load(); const id = setInterval(load, 3000); return () => clearInterval(id); }, [mcp.port, mcp.enabled]);
  const set = (p: Partial<typeof mcp>) => update({ mcp: { ...mcp, ...p } });
  const copy = (text: string) => navigator.clipboard.writeText(text).then(() => toast(true, t("Copié")));
  const status = !mcp.enabled ? ["", t("Arrêté")] : info?.status ? ["bad", info.status] : ["good", t("À l'écoute")];
  return (
    <Card title={t("Serveur MCP")} icon={<Plug size={16} />} sub={t("Pour Claude Code et les autres agents de code")}
      right={mcp.enabled ? <span className={`badge ${status[0]} run`}>{status[1]}</span> : undefined}>
      <Setting title={t("Activer le serveur MCP")} desc={t("HTTP local sur 127.0.0.1, protégé par un jeton. Atlas doit tourner (fenêtre ou barre des tâches).")}>
        <Switch checked={mcp.enabled} onChange={(v) => set({ enabled: v })} />
      </Setting>
      <Setting title={t("Port")}>
<NumberField label={t("Port")} buttons={false} value={mcp.port} min={1024} max={65535} onChange={(v) => set({ port: v })} />
      </Setting>
      <Setting title={t("Autoriser les actions")} desc={t("Sinon, l'agent ne peut que lire. Les actions sensibles demandent votre confirmation dans le client (élicitation MCP) ; un client qui ne sait pas demander est refusé.")}>
        <Switch checked={mcp.actions} onChange={(v) => set({ actions: v })} />
      </Setting>
      {mcp.enabled && info && (
        <div className="setting" style={{ display: "block" }}>
          <div className="txt"><b>{t("Connexion")}</b><small>{t("À lancer une fois dans un terminal (WSL ou Windows) :")}</small></div>
          <div className="mcp-cmd mt">
            <code>{show ? info.command : info.command.replace(info.token, "•".repeat(12))}</code>
            <div className="row" style={{ gap: 4 }}>
              <button className="btn ghost sm icon" title={show ? t("Masquer") : t("Afficher")} onClick={() => setShow(!show)}>{show ? <EyeOff size={14} /> : <Eye size={14} />}</button>
              <button className="btn ghost sm icon" title={t("Copier")} onClick={() => copy(info.command)}><Copy size={14} /></button>
            </div>
          </div>
          <div className="row mt" style={{ gap: 8 }}>
            <span className="muted mono" style={{ fontSize: 12 }}>{info.url}</span>
            <span className="grow" />
            <button className="btn sm" onClick={() => call<string>("mcp_regen_token").then(() => { load(); toast(true, t("Nouveau jeton : reconnectez vos clients")); })}>
              <RefreshCw size={13} />{t("Nouveau jeton")}
            </button>
          </div>
        </div>
      )}
      <div className="row muted" style={{ fontSize: 12, marginTop: 10 }}>
        <ShieldCheck size={14} />{t("Le jeton est rangé dans le Gestionnaire d'identifiants Windows.")}
      </div>
    </Card>
  );
}
