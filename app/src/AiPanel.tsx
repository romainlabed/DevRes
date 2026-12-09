import { ReactNode, useEffect, useRef, useState } from "react";
import { ArrowUp, Bot, Cpu, Check, CheckCircle2, Copy, FolderSearch, History, Loader2, MemoryStick, RotateCcw, ScanSearch, Search, Settings2, ShieldAlert, ShieldCheck, Sparkles, Wrench, X, XCircle } from "lucide-react";
import { ago, AiEvent, bytes, call, Cleanup, ExecResult, Offer, useEvent } from "./api";
import { useNav, useSettings } from "./App";
import { useT } from "./i18n";
import { KIND } from "./pages/Candidates";
import { BusyIcon, Seg, useUi } from "./ui";

type Msg = { role: "user"; text: string } | { role: "ai"; events: AiEvent[] } | { role: "error"; text: string };
type Status = { state: "running" | "done" | "failed" | "declined"; freed?: number; error?: string };

const TOOL: Record<string, [string, ReactNode]> = {
  overview: ["Vue d'ensemble consultée", <Search size={12} />],
  list_cleanups: ["Suggestions de nettoyage lues", <ScanSearch size={12} />],
  list_processes: ["Programmes en cours examinés", <Cpu size={12} />],
  find_dev_caches: ["Caches de dev analysés", <FolderSearch size={12} />],
  find_duplicates: ["Doublons recherchés", <Copy size={12} />],
  propose_plan: ["Plan préparé", <Sparkles size={12} />],
};

const PROMPTS: [string, ReactNode][] = [
  ["Fais une analyse complète et propose un plan", <Sparkles size={14} />],
  ["Libère de la RAM sans rien casser", <MemoryStick size={14} />],
  ["Quels caches de dev ne servent plus ?", <FolderSearch size={14} />],
  ["Cherche les doublons dans mon dossier utilisateur", <Copy size={14} />],
];

const LEVEL: Record<Offer["level"], [string, string, ReactNode]> = {
  safe: ["good", "Sûr", <ShieldCheck size={11} />],
  risky: ["warn", "À vérifier", <Wrench size={11} />],
  sensitive: ["bad", "Sensible", <ShieldAlert size={11} />],
};

/** The little Markdown models write anyway: **bold**, `code`, "- " lists, "#" headings. */
function Md({ text }: { text: string }) {
  const inline = (l: string) => l.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).map((p, i) =>
    p.startsWith("**") && p.endsWith("**") && p.length > 4 ? <b key={i}>{p.slice(2, -2)}</b>
    : p.startsWith("`") && p.endsWith("`") && p.length > 2 ? <code key={i}>{p.slice(1, -1)}</code> : p);
  const blocks: ReactNode[] = [];
  let list: ReactNode[] = [];
  const flush = () => { if (list.length) blocks.push(<ul key={blocks.length}>{list}</ul>); list = []; };
  for (const raw of text.split("\n")) {
    const l = raw.trim();
    const item = l.match(/^(?:[-*•]|\d+[.)])\s+(.*)/);
    if (item) { list.push(<li key={list.length}>{inline(item[1])}</li>); continue; }
    flush();
    if (!l) continue;
    const h = l.match(/^#{1,4}\s+(.*)/);
    blocks.push(h ? <p key={blocks.length}><b>{inline(h[1])}</b></p> : <p key={blocks.length}>{inline(l)}</p>);
  }
  flush();
  return <>{blocks}</>;
}

function PlanCard({ plan, onSettled }: { plan: Extract<AiEvent, { type: "plan" }>; onSettled: () => void }) {
  const t = useT();
  const { confirm, toast } = useUi();
  const [status, setStatus] = useState<Record<string, Status>>({});
  // the user's picks among items that wait for approval; sensitive ones are opt-in
  const [sel, setSel] = useState<Set<string>>(() => new Set(plan.items.filter((o) => o.confirm && o.level !== "sensitive").map((o) => o.id)));
  const [settled, setSettled] = useState(false);
  const started = useRef(false);

  const apply = (res: ExecResult[]) => setStatus((s) => {
    const n = { ...s };
    for (const r of res) n[r.id] = r.ok ? { state: "done", freed: r.measured ?? r.estimated ?? 0 } : { state: "failed", error: r.error };
    return n;
  });
  const exec = async (ids: string[], approved: boolean, declined: string[] = []) => {
    setStatus((s) => ({ ...s, ...Object.fromEntries(ids.map((id) => [id, { state: "running" } as Status])), ...Object.fromEntries(declined.map((id) => [id, { state: "declined" } as Status])) }));
    try { apply(await call<ExecResult[]>("ai_execute", { ids, approved, declined })); }
    catch (e) { toast(false, `${t("Erreur")} : ${String(e)}`); setStatus((s) => ({ ...s, ...Object.fromEntries(ids.map((id) => [id, { state: "failed", error: String(e) } as Status])) })); }
  };

  // what the user's rights allow runs right away
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const auto = plan.items.filter((o) => !o.confirm).map((o) => o.id);
    if (auto.length) exec(auto, false).then(() => { if (!plan.items.some((o) => o.confirm)) { setSettled(true); onSettled(); } });
    else if (!plan.items.length) setSettled(true);
  }, []);

  const waiting = plan.items.filter((o) => o.confirm && !status[o.id]);
  const chosen = waiting.filter((o) => sel.has(o.id));
  const gain = chosen.reduce((a, o) => a + o.gain, 0);
  const freed = Object.values(status).reduce((a, s) => a + (s.state === "done" ? s.freed ?? 0 : 0), 0);
  const run = async () => {
    const sensitive = chosen.filter((o) => o.level === "sensitive");
    if (sensitive.length && !(await confirm({
      title: t("Lancer {n} actions sensibles ?", { n: sensitive.length }), danger: true, confirm: t("Lancer"),
      body: t("Ces actions suppriment des données (volumes Docker, copies de fichiers) ou arrêtent WSL."),
      steps: sensitive.map((o) => `${o.label} — ${bytes(o.gain)}`),
    }))) return;
    await exec(chosen.map((o) => o.id), true, waiting.filter((o) => !sel.has(o.id)).map((o) => o.id));
    setSettled(true);
    onSettled();
  };
  const decline = async () => {
    await call("ai_execute", { ids: [], approved: true, declined: waiting.map((o) => o.id) }).catch(() => {});
    setStatus((s) => ({ ...s, ...Object.fromEntries(waiting.map((o) => [o.id, { state: "declined" } as Status])) }));
    setSettled(true);
    onSettled();
  };
  const toggle = (id: string, v: boolean) => setSel((s) => { const n = new Set(s); if (v) n.add(id); else n.delete(id); return n; });

  return (
    <div className="ai-plan">
      <div className="ai-plan-head">
        <div className="icon-chip"><Sparkles size={15} /></div>
        <div className="grow">
          <b>{t("Plan proposé")}</b>
          <span>{plan.items.length ? t("{n} actions · jusqu'à {g}", { n: plan.items.length, g: bytes(plan.items.reduce((a, o) => a + o.gain, 0)) }) : t("Aucune action applicable")}</span>
        </div>
      </div>
      {plan.summary && <p className="ai-plan-sum">{plan.summary}</p>}
      <div className="ai-items">
        {plan.items.map((o) => {
          const st = status[o.id];
          const [cls, label, icon] = LEVEL[o.level];
          const pickable = o.confirm && !st && !settled;
          return (
            <label className={`ai-item ${st?.state ?? ""}`} key={o.id}>
              <span className="ai-item-ctl">
                {st?.state === "running" ? <Loader2 size={16} className="spin" />
                  : st?.state === "done" ? <CheckCircle2 size={17} color="var(--good)" />
                  : st?.state === "failed" ? <XCircle size={17} color="var(--bad)" />
                  : st?.state === "declined" ? <X size={16} color="var(--text-3)" />
                  : pickable ? <input type="checkbox" checked={sel.has(o.id)} onChange={(e) => toggle(o.id, e.target.checked)} aria-label={o.label} />
                  : <Loader2 size={16} className="spin" />}
              </span>
              <span className="grow" style={{ minWidth: 0 }}>
                <span className="ai-item-top">
                  <span className="ellipsis name" title={o.label}>{o.label}</span>
                  <span className="ai-gain">{bytes(st?.state === "done" ? st.freed : o.gain)}</span>
                </span>
                <span className="ai-item-sub">
                  <span className={`badge ${cls}`}>{icon}{t(label)}</span>
                  <span className="ellipsis">{t(KIND[o.kind]?.[0] ?? o.kind)}{o.resource === "ram" ? " · RAM" : ""}</span>
                  {!o.confirm && !st && <span className="badge acc">{t("auto")}</span>}
                </span>
                {o.reason && <span className="ai-reason">{o.reason}</span>}
                {st?.state === "failed" && <span className="ai-reason err">{st.error}</span>}
                {st?.state === "declined" && <span className="ai-reason">{t("Refusé")}</span>}
              </span>
            </label>
          );
        })}
      </div>
      {waiting.length > 0 && !settled ? (
        <div className="ai-plan-foot">
          <button className="btn ghost sm" onClick={decline}>{t("Tout refuser")}</button>
          <span className="grow" />
          <button className={`btn sm ${chosen.some((o) => o.level === "sensitive") ? "danger solid" : "primary"}`} disabled={!chosen.length} onClick={run}>
            <Check size={14} />{chosen.length ? t("Lancer {n} · {g}", { n: chosen.length, g: bytes(gain) }) : t("Rien de sélectionné")}
          </button>
        </div>
      ) : freed > 0 ? (
        <div className="ai-plan-foot done"><CheckCircle2 size={15} />{t("Libéré : {n}", { n: bytes(freed) })}</div>
      ) : null}
    </div>
  );
}

function Journal() {
  const t = useT();
  const [log, setLog] = useState<Cleanup[] | null>(null);
  const load = () => call<Cleanup[]>("cleanups", { secs: 30 * 86400 }).then(setLog);
  useEffect(() => { load(); }, []);
  useEvent("journal", load);
  if (!log) return <div className="skeleton" style={{ height: 120 }} />;
  const total = log.reduce((a, c) => a + c.gain, 0);
  const by = (src: Cleanup["source"]) => log.filter((c) => c.source === src).reduce((a, c) => a + c.gain, 0);
  return (
    <div className="ai-journal">
      <div className="ai-totals">
        <div><span>{t("30 derniers jours")}</span><b>{bytes(total)}</b></div>
        <div><span>{t("IA")}</span><b>{bytes(by("ai"))}</b></div>
        <div><span>MCP</span><b>{bytes(by("mcp"))}</b></div>
      </div>
      {log.length === 0 ? <div className="empty">{t("Aucune action pour l'instant.")}</div> : (
        <div className="list">
          {log.slice(0, 60).map((c, i) => (
            <div className="li" key={i} style={{ padding: "9px 2px", gap: 10 }}>
              <span className={`ai-src ${c.source}`}>{c.source === "mcp" ? "MCP" : c.source === "ai" ? t("IA") : "App"}</span>
              <span className="grow" style={{ minWidth: 0 }}>
                <span className="ellipsis name" title={c.label} style={{ display: "block" }}>{c.label}</span>
                <span className="muted" style={{ fontSize: 11.5 }}>{t(KIND[c.kind]?.[0] ?? c.kind)} · {t("il y a {t}", { t: ago(c.ts) })}</span>
              </span>
              <span className="num">{bytes(c.gain)}</span>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Floating AI button (bottom right) and its side panel: chat, plan to approve, journal. */
export default function AiPanel() {
  const t = useT();
  const nav = useNav();
  const { settings } = useSettings();
  const ai = settings.ai;
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"chat" | "journal">("chat");
  const [msgs, setMsgs] = useState<Msg[]>([]);
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  const [ready, setReady] = useState(true);
  const [model, setModel] = useState("");
  const scroller = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);

  // the window (and this state) is rebuilt when reopened from the tray: start the model on a clean page too
  useEffect(() => { call("ai_reset"); }, []);
  useEffect(() => { call<boolean>("ai_has_key", { provider: ai.provider }).then(setReady); }, [ai.provider, open]);
  useEffect(() => { scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" }); }, [msgs, busy]);
  useEffect(() => { if (open && tab === "chat") input.current?.focus(); }, [open, tab]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape" && open && !document.querySelector(".overlay")) setOpen(false); };
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [open]);

  const send = async (q: string) => {
    q = q.trim();
    if (!q || busy) return;
    setText("");
    setMsgs((m) => [...m, { role: "user", text: q }]);
    setBusy(true);
    try {
      const r = await call<{ events: AiEvent[]; provider: string; model: string }>("ai_chat", { text: q });
      setModel(`${r.provider} · ${r.model}`);
      setMsgs((m) => [...m, { role: "ai", events: r.events }]);
    } catch (e) {
      setMsgs((m) => [...m, { role: "error", text: String(e) }]);
    } finally {
      setBusy(false);
    }
  };
  const reset = () => { call("ai_reset"); setMsgs([]); };
  const autonomy = { ask: t("Tout demander"), safe: t("Sûr en auto"), all: t("Tout en auto") }[ai.autonomy];
  const goSettings = () => { location.hash = "ai"; nav("settings"); setOpen(false); };

  return (
    <>
      <button className={`ai-fab ${open ? "hide" : ""}`} onClick={() => setOpen(true)} title={t("Assistant IA")} aria-label={t("Assistant IA")}>
        <Sparkles size={22} />
      </button>
      <aside className={`ai-panel ${open ? "open" : ""}`} aria-hidden={!open} aria-label={t("Assistant IA")}>
        <header className="ai-head">
          <div className="ai-avatar"><Sparkles size={16} /></div>
          <div className="grow" style={{ minWidth: 0 }}>
            <b>{t("Assistant IA")}</b>
            <span className="ellipsis">{model || `${ai.provider === "claude" ? "Claude" : ai.provider === "openai" ? "OpenAI" : "Ollama"}${ai.model ? ` · ${ai.model}` : ""}`}</span>
          </div>
          <button className="btn ghost sm icon" title={t("Nouvelle conversation")} onClick={reset} disabled={busy || !msgs.length}><RotateCcw size={15} /></button>
          <button className="btn ghost sm icon" title={t("Réglages de l'IA")} onClick={goSettings}><Settings2 size={15} /></button>
          <button className="btn ghost sm icon" title={t("Fermer")} onClick={() => setOpen(false)}><X size={16} /></button>
        </header>
        <div className="ai-bar">
          <Seg value={tab} onChange={setTab} options={[["chat", <><Bot size={14} />{t("Discussion")}</>], ["journal", <><History size={14} />{t("Journal")}</>]]} />
          <button className="ai-rights" onClick={goSettings} title={t("Droits de l'IA")}>
            {ai.autonomy === "ask" ? <ShieldCheck size={13} /> : <ShieldAlert size={13} />}{autonomy}
          </button>
        </div>

        {tab === "journal" ? <div className="ai-body"><Journal /></div> : (
          <>
            <div className="ai-body" ref={scroller}>
              {!ready && (
                <div className="note warn" style={{ marginBottom: 12 }}>
                  <ShieldAlert size={16} style={{ flex: "none" }} />
                  <span className="grow">{t("Aucune clé API enregistrée pour ce fournisseur.")}</span>
                  <button className="btn sm" onClick={goSettings}>{t("Configurer")}</button>
                </div>
              )}
              {msgs.length === 0 && (
                <div className="ai-welcome">
                  <div className="ai-orb"><Sparkles size={26} /></div>
                  <b>{t("Que voulez-vous libérer ?")}</b>
                  <p>{t("L'IA regarde la RAM, les caches, Docker et les disques, puis vous propose un plan. Vous gardez la main selon les droits que vous lui donnez.")}</p>
                  <div className="ai-prompts">
                    {PROMPTS.map(([p, icon]) => <button key={p} className="ai-prompt" disabled={!ready} onClick={() => send(t(p))}>{icon}{t(p)}</button>)}
                  </div>
                </div>
              )}
              {msgs.map((m, i) =>
                m.role === "user" ? <div key={i} className="ai-msg user">{m.text}</div>
                : m.role === "error" ? <div key={i} className="ai-msg error"><XCircle size={15} style={{ flex: "none" }} /><span>{m.text}</span></div>
                : (
                  <div key={i} className="ai-turn">
                    {m.events.some((e) => e.type === "tool") && (
                      <div className="ai-tools">
                        {[...new Set(m.events.filter((e): e is Extract<AiEvent, { type: "tool" }> => e.type === "tool" && e.name !== "propose_plan").map((e) => e.name))].map((n) => (
                          <span key={n} className="ai-tool">{TOOL[n]?.[1]}{t(TOOL[n]?.[0] ?? n)}</span>
                        ))}
                      </div>
                    )}
                    {m.events.map((e, j) =>
                      e.type === "text" ? <div key={j} className="ai-msg md"><Md text={e.text} /></div>
                      : e.type === "plan" ? <PlanCard key={j} plan={e} onSettled={() => {}} />
                      : null)}
                  </div>
                ))}
              {busy && <div className="ai-thinking"><span /><span /><span />{t("L'IA analyse votre machine…")}</div>}
            </div>
            <form className="ai-compose" onSubmit={(e) => { e.preventDefault(); send(text); }}>
              <textarea ref={input} rows={1} value={text} placeholder={t("Demandez une analyse, un nettoyage…")} disabled={!ready}
                onChange={(e) => { setText(e.target.value); e.target.style.height = "auto"; e.target.style.height = `${Math.min(120, e.target.scrollHeight)}px`; }}
                onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(text); } }} />
              <button className="btn primary icon" type="submit" disabled={!text.trim() || busy || !ready} title={t("Envoyer")}>
                <BusyIcon on={busy} icon={<ArrowUp size={16} />} />
              </button>
            </form>
          </>
        )}
      </aside>
    </>
  );
}
