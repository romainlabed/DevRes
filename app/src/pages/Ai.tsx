import { useEffect, useState } from "react";
import { AlertTriangle, Bot, Coins, Copy, Eye, EyeOff, Plug, RefreshCw, ShieldCheck, ShieldHalf } from "lucide-react";
import { Autonomy, call, Sensitive } from "../api";
import { useSettings } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, NumberField, PillMenu, Seg, Setting, Switch, useRunner, useUi } from "../ui";

type Tag = "default" | "reco" | "overkill" | "";
type Model = { id: string; name: string; cost: string; tag: Tag; note: string };
// Prices per million tokens (input / output) or download size, checked on 08/12/2026. First entry = default (mirror of ai::default_model).
const MODELS: Record<"claude" | "openai" | "ollama", Model[]> = {
  claude: [
    { id: "claude-haiku-5-5", name: "Claude Haiku 5.5", cost: "0,10 $ / 0,50 $", tag: "default", note: "Rapide et très peu cher : largement suffisant pour lire l'état de la machine et classer quoi couper." },
    { id: "claude-sonnet-5-5", name: "Claude Sonnet 5.5", cost: "2 $ / 10 $", tag: "reco", note: "Explications plus fines sur les cas ambigus (service à garder ou non, risque d'une suppression)." },
    { id: "claude-opus-5-5", name: "Claude Opus 5.5", cost: "4 $ / 20 $", tag: "overkill", note: "Fait pour le code et les tâches longues : surdimensionné pour cette analyse." },
    { id: "claude-fable-5-2", name: "Claude Fable 5.2", cost: "8 $ / 40 $", tag: "overkill", note: "Le plus puissant et le plus cher : aucun gain ici." },
  ],
  openai: [
    { id: "gpt-6-luna", name: "GPT-6 Luna", cost: "0,10 $ / 0,50 $", tag: "default", note: "Le plus économique, pensé pour les tâches courtes et ciblées comme celle-ci." },
    { id: "gpt-6.2-sol", name: "GPT-6.2 Sol", cost: "2 $ / 10 $", tag: "reco", note: "Plus nuancé sur les cas ambigus, pour un coût encore raisonnable." },
    { id: "gpt-6.2-astra", name: "GPT-6.2 Astra", cost: "8 $ / 40 $", tag: "overkill", note: "Modèle phare pour les projets difficiles : surdimensionné ici." },
  ],
  ollama: [
    { id: "qwen3:4b", name: "Qwen3 4B", cost: "2,5 Go", tag: "default", note: "Petit et rapide, tourne sur la plupart des PC. Gratuit, rien ne quitte la machine." },
    { id: "qwen3:8b", name: "Qwen3 8B", cost: "5,2 Go", tag: "reco", note: "Meilleures recommandations si vous avez au moins 16 Go de RAM ou une carte graphique." },
    { id: "qwen3:14b", name: "Qwen3 14B", cost: "9,3 Go", tag: "", note: "Plus précis mais lent sans carte graphique ; il occupe lui-même beaucoup de mémoire." },
  ],
};
const CUSTOM = "__custom__";

/** $ per million tokens [input, output] read from the catalog; ids returned by the API may carry a date suffix. */
function price(provider: string, model: string): [number, number] | null {
  if (provider === "ollama") return [0, 0];
  const m = MODELS[provider as "claude" | "openai"]?.find((x) => model === x.id || model.startsWith(`${x.id}-`));
  const n = m?.cost.match(/[\d,]+/g)?.map((x) => parseFloat(x.replace(",", ".")));
  return n && n.length === 2 ? [n[0], n[1]] : null;
}

type Usage = { provider: string; model: string; calls: number; input: number; output: number };

/** Tokens spent by the assistant and their estimated cost (Settings page). */
export function AiUsageCard() {
  const t = useT();
  const { settings } = useSettings();
  const [period, setPeriod] = useState<"30" | "all">("30");
  const [rows, setRows] = useState<Usage[] | null>(null);
  useEffect(() => { call<Usage[]>("ai_usage", { secs: period === "30" ? 30 * 86400 : 100 * 365 * 86400 }).then(setRows).catch(() => setRows([])); }, [period]);
  const loc = settings.language === "fr" ? "fr-FR" : "en-US";
  const usd = (v: number) => v.toLocaleString(loc, { style: "currency", currency: "USD", currencyDisplay: "narrowSymbol", minimumFractionDigits: 2, maximumFractionDigits: v > 0 && v < 1 ? 4 : 2 });
  const tok = (v: number) => v.toLocaleString(loc, { notation: "compact", maximumFractionDigits: 1 });
  const cost = (u: Usage) => { const p = price(u.provider, u.model); return p ? (u.input * p[0] + u.output * p[1]) / 1e6 : null; };
  const list = rows ?? [];
  const total = list.reduce((a, u) => a + (cost(u) ?? 0), 0);
  const unknown = list.some((u) => cost(u) == null);
  const sum = (k: "calls" | "input" | "output") => list.reduce((a, u) => a + u[k], 0);
  const name = (u: Usage) => MODELS[u.provider as "claude"]?.find((x) => u.model === x.id || u.model.startsWith(`${x.id}-`))?.name ?? u.model;

  return (
    <Card title={t("Utilisation et coût")} icon={<Coins size={16} />} sub={t("Calculés à partir des tokens de chaque requête")}
      right={<Seg value={period} onChange={setPeriod} options={[["30", t("30 jours")], ["all", t("Depuis le début")]]} />}>
      <div className="usage-tiles">
        <div><small>{t("Coût estimé")}</small><b>{usd(total)}{unknown && "+"}</b></div>
        <div><small>{t("Requêtes")}</small><b>{sum("calls").toLocaleString(loc)}</b></div>
        <div><small>{t("Tokens entrée / sortie")}</small><b>{tok(sum("input"))} <span className="muted">/</span> {tok(sum("output"))}</b></div>
      </div>
      {rows && list.length === 0 && <div className="muted" style={{ fontSize: 13, marginTop: 12 }}>{t("Aucune requête sur la période.")}</div>}
      {list.length > 0 && (
        <div style={{ marginTop: 6 }}>
          {list.map((u) => {
            const c = cost(u);
            return (
              <div className="usage-row" key={u.provider + u.model}>
                <span className="ellipsis"><b>{name(u)}</b> <span className="muted" style={{ fontSize: 12 }}>· {t("{n} requêtes", { n: u.calls })}</span></span>
                <span className="muted">{tok(u.input)} / {tok(u.output)}</span>
                <b>{u.provider === "ollama" ? t("Gratuit") : c == null ? "?" : usd(c)}</b>
              </div>
            );
          })}
        </div>
      )}
      <div className="row muted" style={{ fontSize: 12, marginTop: 12, alignItems: "flex-start" }}>
        <AlertTriangle size={14} style={{ flex: "none", marginTop: 1 }} />
        <span>{t("Estimation au tarif public de chaque modèle. Le solde de crédits restant n'est visible que sur la console du fournisseur.")}{unknown && ` ${t("« ? » : modèle sans tarif connu.")}`}</span>
      </div>
    </Card>
  );
}

/** Provider, model, key and masking of the assistant (Settings page). */
export function AiProviderCard() {
  const t = useT();
  const { settings, update } = useSettings();
  const { run, busy } = useRunner();
  const ai = settings.ai;
  const [hasKey, setHasKey] = useState(false);
  const [key, setKey] = useState("");
  const [preview, setPreview] = useState<unknown>(null);

  const [installed, setInstalled] = useState<string[] | null>(null);
  const [custom, setCustom] = useState(false);
  useEffect(() => { call<boolean>("ai_has_key", { provider: ai.provider }).then(setHasKey); }, [ai.provider]);
  useEffect(() => {
    if (ai.provider !== "ollama") return;
    setInstalled(null);
    call<string[]>("ai_ollama_models", { url: ai.ollama_url }).then(setInstalled).catch(() => setInstalled([]));
  }, [ai.provider, ai.ollama_url]);

  const catalog = MODELS[ai.provider];
  const extra = ai.provider === "ollama" ? (installed ?? []).filter((n) => !catalog.some((m) => m.id === n || `${m.id}:latest` === n)) : [];
  const current = ai.model || catalog[0].id;
  const known = catalog.find((m) => m.id === current);
  const isCustom = custom || (!known && !extra.includes(current));
  const tagLabel: Record<Tag, string> = { default: t("Par défaut"), reco: t("Recommandé"), overkill: t("Surdimensionné"), "": "" };
  const tagClass: Record<Tag, string> = { default: "acc", reco: "good", overkill: "warn", "": "" };
  const isInstalled = (id: string) => installed?.some((n) => n === id || n === `${id}:latest`);
  const setAi = (p: Partial<typeof ai>) => update({ ai: { ...ai, ...p } });

  return (
    <Card title={t("Fournisseur et modèle")} icon={<Bot size={16} />} sub={t("Utilisés par le panneau IA")}
      right={<button className="btn sm" disabled={busy === "pv"} onClick={() => run("pv", () => call("ai_preview"), { done: (p) => { setPreview(p); return t("Données envoyées"); } })}>
        <BusyIcon on={busy === "pv"} icon={<Eye size={14} />} />{t("Voir ce qui est envoyé")}</button>}>
      <Setting title={t("Fournisseur")}>
        <Seg value={ai.provider} onChange={(p) => { setCustom(false); setAi({ provider: p, model: "" }); }} options={[["claude", "Claude"], ["openai", "OpenAI"], ["ollama", "Ollama"]]} />
      </Setting>
      <div className="setting" style={{ display: "block" }}>
        <div className="row" style={{ justifyContent: "space-between" }}>
          <div className="txt"><b>{t("Modèle")}</b></div>
          <PillMenu field width={260} label={t("Modèle")} value={isCustom ? CUSTOM : current} onChange={(v) => {
            if (v === CUSTOM) { setCustom(true); return; }
            setCustom(false);
            setAi({ model: v === catalog[0].id ? "" : v });
          }} options={[
            ...catalog.map((m) => ({ value: m.id, label: m.name, hint: m.tag ? tagLabel[m.tag] : undefined })),
            ...extra.map((n) => ({ value: n, label: n, group: t("Installés") })),
            { value: CUSTOM, label: t("Autre modèle…"), group: extra.length ? t("Autre") : undefined },
          ]} />
        </div>
        {isCustom ? (
          <input className="input" style={{ width: "100%", marginTop: 8 }} placeholder={t("Identifiant exact du modèle")} value={ai.model} onChange={(e) => setAi({ model: e.target.value })} />
        ) : known ? (
          <div className="model-note">
            <div className="row" style={{ gap: 6 }}>
              {known.tag && <span className={`badge ${tagClass[known.tag]}`}>{tagLabel[known.tag]}</span>}
              <span className="muted" style={{ whiteSpace: "nowrap", fontVariantNumeric: "tabular-nums" }}>{known.cost}{ai.provider === "ollama" ? "" : ` ${t("par million de tokens")}`}</span>
            </div>
            <p>{t(known.note)}</p>
            {ai.provider === "ollama" && installed && !isInstalled(known.id) && (
              <p className="muted">{t("Pas encore installé :")} <span className="mono">ollama pull {known.id}</span></p>
            )}
          </div>
        ) : null}
      </div>
      {ai.provider === "ollama" ? (
        <Setting title="URL">
          <input className="input" style={{ width: 210 }} value={ai.ollama_url} onChange={(e) => setAi({ ollama_url: e.target.value })} />
        </Setting>
      ) : (
        <div className="setting" style={{ display: "block" }}>
          <div className="txt"><b>{t("Clé API")}</b></div>
          <div className="row" style={{ marginTop: 8 }}>
            <input className="input grow" type="password" placeholder={t("Coller une clé…")} value={key} onChange={(e) => setKey(e.target.value)} />
            <button className="btn" disabled={!key} onClick={() => run("key", () => call("ai_set_key", { provider: ai.provider, key }), { done: () => { setKey(""); setHasKey(true); } })}>{t("Enregistrer")}</button>
          </div>
          <div className="row muted" style={{ fontSize: 12, marginTop: 8 }}>
            <ShieldCheck size={14} color={hasKey ? "var(--good)" : undefined} />
            {hasKey ? t("Clé enregistrée dans le Gestionnaire d'identifiants Windows") : t("Aucune clé enregistrée")}
            {hasKey && <button className="btn ghost sm" style={{ marginLeft: "auto" }} onClick={() => run("del", () => call("ai_set_key", { provider: ai.provider, key: "" }), { done: () => setHasKey(false) })}>{t("Supprimer")}</button>}
          </div>
        </div>
      )}
      <Setting title={t("Masquage")}>
        <PillMenu field width={280} label={t("Masquage")} value={ai.masking} onChange={(m) => setAi({ masking: m })} options={[
          { value: "strict", label: t("Strict : noms et chiffres agrégés") },
          { value: "args", label: t("Avec commandes masquées") },
        ]} />
      </Setting>
      {preview != null && (
        <div className="setting" style={{ display: "block" }}>
          <div className="row" style={{ justifyContent: "space-between" }}>
            <div className="txt"><b>{t("Données envoyées")}</b><small>{t("Vue d'ensemble telle que l'IA la reçoit")}</small></div>
            <button className="btn ghost sm" onClick={() => setPreview(null)}><EyeOff size={14} />{t("Masquer")}</button>
          </div>
          <pre className="json" style={{ maxHeight: 260, marginTop: 8 }}>{JSON.stringify(preview, null, 2)}</pre>
        </div>
      )}
    </Card>
  );
}

const AUTONOMY: Record<Autonomy, [string, string]> = {
  ask: ["Tout demander", "L'IA propose un plan ; rien ne s'exécute sans votre accord, action par action ou tout d'un coup."],
  safe: ["Sûr en auto", "Ce qui revient tout seul (caches, images Docker inutilisées, cache de build) ou s'annule en un clic (priorités du processeur) s'exécute dès que l'IA le propose. Le reste attend votre accord."],
  all: ["Tout en auto", "Tout s'exécute dès que l'IA le propose, sauf les actions sensibles qui demandent toujours (si leur interrupteur est activé)."],
};

const SENSITIVE: [Sensitive, string, string][] = [
  ["wsl_stop", "Arrêt de WSL", "Compactage d'un disque virtuel ou mode sparse : WSL s'arrête, les sessions en cours sont coupées. Jamais possible via MCP."],
  ["force_kill", "Arrêt forcé d'une app Windows", "L'app est coupée net : le travail non enregistré est perdu. La fermeture normale, elle, laisse l'app demander d'enregistrer."],
  ["docker_volume", "Suppression de volumes Docker", "Bases de données et fichiers de vos projets : perdus définitivement."],
  ["duplicates", "Suppression de doublons", "Une copie de vos fichiers part à la Corbeille."],
];

/** What the assistant may run without asking (Settings page). */
export function AiRightsCard() {
  const t = useT();
  const { settings, update } = useSettings();
  const { confirm } = useUi();
  const ai = settings.ai;
  const setConfirm = async (k: Sensitive, v: boolean, label: string) => {
    if (!v && !(await confirm({
      title: t("Ne plus demander pour « {name} » ?", { name: t(label) }), danger: true, confirm: t("Ne plus demander"),
      body: t("En mode Tout en auto, l'IA pourra lancer ces actions sans vous demander. Des données peuvent être perdues définitivement."),
    }))) return;
    await update({ ai: { ...ai, confirm: { ...ai.confirm, [k]: v } } });
  };
  return (
    <Card title={t("Droits de l'IA")} icon={<ShieldHalf size={16} />} sub={t("Plus vous lui donnez de droits, moins elle vous demande.")}>
      <div className="setting" style={{ display: "block" }}>
        <Seg value={ai.autonomy} onChange={(v) => update({ ai: { ...ai, autonomy: v } })}
          options={(Object.keys(AUTONOMY) as Autonomy[]).map((k) => [k, t(AUTONOMY[k][0])])} />
        <p className="muted" style={{ margin: "10px 0 0", fontSize: 12.5, lineHeight: 1.5 }}>{t(AUTONOMY[ai.autonomy][1])}</p>
      </div>
      <div className="section-sub">{t("Toujours demander, quels que soient les droits")}</div>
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
