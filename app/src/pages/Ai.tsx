import { useEffect, useState } from "react";
import { Bot, Eye, KeyRound, ShieldCheck, Sparkles } from "lucide-react";
import { call } from "../api";
import { useSettings } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Seg, Setting, useRunner } from "../ui";

type Reco = { title: string; explanation: string; target: string; resource: "ram" | "disk"; gain_gb: number; risk: "low" | "medium" | "high" };
type Result = { summary: string; recommendations: Reco[]; model: string; provider: string };
const DEFAULT_MODEL = { claude: "claude-opus-5-5", openai: "gpt-5", ollama: "llama3.2" };

export default function Ai() {
  const t = useT();
  const { settings, update } = useSettings();
  const { run, busy } = useRunner();
  const ai = settings.ai;
  const [hasKey, setHasKey] = useState(false);
  const [key, setKey] = useState("");
  const [preview, setPreview] = useState<unknown>(null);
  const [result, setResult] = useState<Result | null>(null);

  useEffect(() => { call<boolean>("ai_has_key", { provider: ai.provider }).then(setHasKey); }, [ai.provider]);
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
            <Seg value={ai.provider} onChange={(p) => setAi({ provider: p, model: "" })} options={[["claude", "Claude"], ["openai", "OpenAI"], ["ollama", "Ollama"]]} />
          </Setting>
          <Setting title={t("Modèle")}>
            <input className="input" style={{ width: 170 }} placeholder={DEFAULT_MODEL[ai.provider]} value={ai.model} onChange={(e) => setAi({ model: e.target.value })} />
          </Setting>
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
