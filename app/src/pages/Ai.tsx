import { useEffect, useState } from "react";
import { Bot, Eye, KeyRound, ShieldCheck, Sparkles } from "lucide-react";
import { call } from "../api";
import { useSettings } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Seg, Setting, useRunner } from "../ui";

type Reco = { title: string; explanation: string; target: string; resource: "ram" | "disk"; gain_gb: number; risk: "low" | "medium" | "high" };
type Result = { summary: string; recommendations: Reco[]; model: string; provider: string };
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

export default function Ai() {
  const t = useT();
  const { settings, update } = useSettings();
  const { run, busy } = useRunner();
  const ai = settings.ai;
  const [hasKey, setHasKey] = useState(false);
  const [key, setKey] = useState("");
  const [preview, setPreview] = useState<unknown>(null);
  const [result, setResult] = useState<Result | null>(null);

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
  const risk = { low: ["good", t("Risque faible")], medium: ["warn", t("Risque moyen")], high: ["bad", t("Risque élevé")] } as const;

  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Assistant IA")}</h1><p>{t("L'IA explique et recommande. Elle ne déclenche jamais d'action : c'est vous qui cliquez.")}</p></div>
        <div className="actions">
          <button className="btn" disabled={busy === "pv"} onClick={() => run("pv", () => call("ai_preview"), { done: (p) => { setPreview(p); return t("Données envoyées"); } })}>
            <BusyIcon on={busy === "pv"} icon={<Eye size={15} />} />{t("Voir ce qui sera envoyé")}
          </button>
          <button className="btn primary" disabled={!hasKey || busy === "an"} onClick={() => run("an", () => call<Result>("ai_analyze"), { done: (r) => { setResult(r); return `${r.provider} · ${r.model}`; } })}>
            <BusyIcon on={busy === "an"} icon={<Sparkles size={15} />} />{busy === "an" ? t("Analyse en cours…") : t("Lancer l'analyse")}
          </button>
        </div>
      </div>

      <div className="grid g-2-1">
        <div className="stack">
          {result ? (
            <Card title={t("Recommandations")} icon={<Sparkles size={16} />} sub={`${result.provider} · ${result.model}`}>
              <div className="summary">{result.summary}</div>
              <div className="stack mt" style={{ gap: 10 }}>
                {result.recommendations.map((r, i) => (
                  <div className="reco" key={i}>
                    <h4>
                      {r.title}
                      <span className="grow" />
                      <span className="badge">{r.resource === "ram" ? "RAM" : t("Disque")} · {r.gain_gb.toLocaleString()} {settings.language === "fr" ? "Go" : "GB"}</span>
                      <span className={`badge ${risk[r.risk][0]}`}>{risk[r.risk][1]}</span>
                    </h4>
                    <p>{r.explanation}</p>
                    <div className="mono muted" style={{ marginTop: 6 }}>{r.target}</div>
                  </div>
                ))}
              </div>
            </Card>
          ) : (
            <Card>
              <div className="empty">
                <div className="big"><Bot size={26} /></div>
                <b>{t("Assistant IA")}</b>
                {t("L'IA explique et recommande. Elle ne déclenche jamais d'action : c'est vous qui cliquez.")}
              </div>
            </Card>
          )}
          {preview != null && (
            <Card title={t("Données envoyées")} icon={<Eye size={16} />}>
              <pre className="json">{JSON.stringify(preview, null, 2)}</pre>
            </Card>
          )}
        </div>

        <Card title={t("Paramètres")} icon={<KeyRound size={16} />}>
          <Setting title={t("Fournisseur")}>
            <Seg value={ai.provider} onChange={(p) => { setCustom(false); setAi({ provider: p, model: "" }); }} options={[["claude", "Claude"], ["openai", "OpenAI"], ["ollama", "Ollama"]]} />
          </Setting>
          <div className="setting" style={{ display: "block" }}>
            <div className="row" style={{ justifyContent: "space-between" }}>
              <div className="txt"><b>{t("Modèle")}</b></div>
              <select className="select" style={{ width: 230 }} value={isCustom ? CUSTOM : current} onChange={(e) => {
                const v = e.target.value;
                if (v === CUSTOM) { setCustom(true); return; }
                setCustom(false);
                setAi({ model: v === catalog[0].id ? "" : v });
              }}>
                {catalog.map((m) => <option key={m.id} value={m.id}>{m.name}{m.tag ? ` · ${tagLabel[m.tag]}` : ""}</option>)}
                {extra.length > 0 && <optgroup label={t("Installés")}>{extra.map((n) => <option key={n} value={n}>{n}</option>)}</optgroup>}
                <option value={CUSTOM}>{t("Autre modèle…")}</option>
              </select>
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
            <select className="select" value={ai.masking} onChange={(e) => setAi({ masking: e.target.value as "strict" | "args" })}>
              <option value="strict">{t("Strict : noms et chiffres agrégés")}</option>
              <option value="args">{t("Avec commandes masquées")}</option>
            </select>
          </Setting>
        </Card>
      </div>
    </div>
  );
}
