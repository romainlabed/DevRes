import { useEffect, useState } from "react";
import { Copy, Hand, RefreshCw, ShieldAlert, Wand2, Zap } from "lucide-react";
import { Access, AgentId, AgentsInfo, call, Limit, Settings, useEvent } from "./api";
import { useSettings } from "./App";
import { useT } from "./i18n";
import { BusyIcon, level, PillMenu, useUi } from "./ui";

export const AGENTS: Record<AgentId, { name: string; install: string; login: string }> = {
  claude: { name: "Claude Code", install: "curl -fsSL https://claude.ai/install.sh | bash", login: "claude auth login" },
  codex: { name: "Codex", install: "npm install -g @openai/codex", login: "codex login" },
  antigravity: { name: "Antigravity", install: "curl -fsSL https://antigravity.google/cli/install.sh | bash", login: "agy" },
};
export const AGENT_IDS = Object.keys(AGENTS) as AgentId[];
export const AgentMark = ({ agent, size = 16 }: { agent: AgentId; size?: number }) => <img src={`/ai/${agent}-color.svg`} width={size} height={size} alt="" draggable={false} />;

let refreshing: Promise<unknown> | null = null;
/** Models, limits and problems of each agent, read again when older than an hour while `on`. */
export function useAgents(on: boolean) {
  const { settings } = useSettings();
  const { agent, distro } = settings.ai;
  const [info, setInfo] = useState<AgentsInfo>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const refresh = async () => {
    setBusy(true);
    try { await (refreshing ??= call("ai_agents", { refresh: true }).finally(() => { refreshing = null; })); setError(""); }
    catch (e) { setError(String(e)); }
    finally { setBusy(false); }
  };
  useEvent<AgentsInfo>("ai-agents", setInfo);
  useEffect(() => {
    if (!on) return;
    call<AgentsInfo>("ai_agents", { refresh: false }).then((i) => { setInfo(i); if (Date.now() / 1000 - (i[agent]?.checked_at ?? 0) > 3600) refresh(); });
  }, [on, agent, distro]);
  return { info, busy, error, refresh };
}
export type Agents = ReturnType<typeof useAgents>;

/** Agent, model and effort, as the agents themselves offer them. Kept in the settings. */
export function AgentPickers({ agents, field, onAgent }: { agents: Agents; field?: boolean; onAgent?: () => Promise<boolean> }) {
  const t = useT();
  const { settings: { ai }, update } = useSettings();
  const { models = [], defaults } = agents.info[ai.agent] ?? {};
  const mine = ai.choices[ai.agent] ?? { model: "", effort: "" };
  const base = models.find((m) => (defaults?.model ? m.value === defaults.model || m.id === defaults.model : m.default));
  const used = mine.model ? models.find((m) => m.value === mine.model) : base;
  const efforts = used?.efforts ?? [];
  const set = (p: Partial<typeof mine>) => update({ ai: { ...ai, choices: { ...ai.choices, [ai.agent]: { ...mine, ...p } } } });
  const effortName: Record<string, string> = { low: t("Léger"), medium: t("Moyen"), high: t("Élevé"), xhigh: t("Très élevé"), max: t("Maximum") };
  const auto = defaults?.effort ?? used?.effort;
  const byDefault = t("Par défaut");
  return (
    <>
      <PillMenu field={field} label={t("Agent")} value={ai.agent} onChange={async (a) => { if (a !== ai.agent && (await onAgent?.()) !== false) update({ ai: { ...ai, agent: a } }); }}
        options={AGENT_IDS.map((a) => ({ value: a, label: AGENTS[a].name, icon: <AgentMark agent={a} />, hint: agents.info[a]?.error ? problem(agents.info[a]!.error!, t) : undefined }))} />
      <PillMenu field={field} label={t("Modèle")} value={mine.model} onChange={(model) => set({ model, effort: models.find((m) => m.value === model)?.efforts?.includes(mine.effort) ? mine.effort : "" })}
        options={[
          { value: "", label: base?.name ?? defaults?.model ?? byDefault, hint: base || defaults?.model ? byDefault : undefined },
          ...(mine.model && !used ? [{ value: mine.model, label: mine.model }] : []),
          ...models.map((m) => ({ value: m.value, label: m.name })),
        ]} />
      {efforts.length > 0 && <PillMenu field={field} label={t("Effort")} value={mine.effort} onChange={(effort) => set({ effort })}
        options={[{ value: "", label: auto ? effortName[auto] ?? auto : byDefault, hint: auto ? byDefault : undefined }, ...efforts.map((e) => ({ value: e, label: effortName[e] ?? e }))]} />}
    </>
  );
}

export const ACCESS: Record<Access, [string, string, React.ReactNode]> = {
  ask: ["Demander", "Vous validez chaque commande et chaque modification.", <Hand size={14} />],
  auto: ["Automatique", "L'agent agit seul. Ce qu'il juge risqué est bloqué ou vous est demandé.", <Wand2 size={14} />],
  full: ["Accès total", "Rien ne vous est demandé, même pour supprimer.", <Zap size={14} />],
};
/** Full access is confirmed once, when it is chosen. */
export function useAccessConfirm() {
  const t = useT();
  const { confirm } = useUi();
  return async (a: Access) => a !== "full" || confirm({
    title: t("Donner un accès total à l'agent ?"), danger: true, confirm: t("Donner l'accès total"),
    body: t("Il pourra lancer n'importe quelle commande et supprimer des fichiers, sous Windows et WSL, sans vous demander. Une erreur du modèle peut faire perdre des données."),
  });
}

/** Known problems in words, else what the agent said. */
export function problem(e: string, t: ReturnType<typeof useT>): string {
  return { agent_missing: t("Pas installé dans WSL"), signed_out: t("Pas connecté"), agent_silent: t("L'agent ne répond pas."), agent_stopped: t("L'agent s'est arrêté."), no_wsl: t("Aucune distribution WSL trouvée.") }[kindOf(e)] ?? e;
}
const kindOf = (e: string) => (e === "not_signed_in" || /not (logged|signed) in|please (log|sign) ?in|run \/login|codex login|unauthori[sz]ed|authentication (required|failed|error)|invalid authentication|\b401\b/i.test(e) ? "signed_out" : e);

/** What is wrong with an agent, and the command that fixes it. */
export function AgentProblem({ agent, error, busy, refresh }: { agent: AgentId; error: string; busy: boolean; refresh: () => void }) {
  const t = useT();
  const { toast } = useUi();
  const kind = kindOf(error);
  const fix = kind === "agent_missing" ? AGENTS[agent].install : kind === "signed_out" ? AGENTS[agent].login : "";
  return (
    <div className="note warn ai-problem">
      <ShieldAlert size={16} style={{ flex: "none" }} />
      <div className="grow" style={{ minWidth: 0 }}>
        <b>{AGENTS[agent].name} : {problem(error, t)}</b>
        {fix && <><span>{t("Lancez cette commande dans WSL, puis vérifiez.")}</span>
          <div className="mcp-cmd"><code>{fix}</code><button className="btn ghost sm icon" title={t("Copier")} onClick={() => navigator.clipboard.writeText(fix).then(() => toast(true, t("Copié")))}><Copy size={14} /></button></div></>}
        <button className="btn sm" disabled={busy} onClick={refresh}><BusyIcon on={busy} icon={<RefreshCw size={13} />} />{t("Vérifier")}</button>
      </div>
    </div>
  );
}

/** A window that started again since the last reading is empty. */
export const usedNow = (l: Limit) => (l.resets_at && l.resets_at * 1000 < Date.now() ? 0 : Math.round(l.used));
export const windowName = (l: Limit, lang: Settings["language"]) => !l.minutes ? l.name ?? "" : l.minutes < 1440 ? `${Math.round(l.minutes / 60)} h` : `${Math.round(l.minutes / 1440)} ${lang === "fr" ? "j" : "d"}`;
export function Limits({ list }: { list?: Limit[] | null }) {
  const { settings: { language } } = useSettings();
  return <>{(list ?? []).slice(0, 2).map((l, i) => <span key={i} className={`ai-limit ${level(usedNow(l))}`} title={l.resets_at ? new Date(l.resets_at * 1000).toLocaleString(language) : undefined}>{windowName(l, language)} <b>{usedNow(l)} %</b></span>)}</>;
}
