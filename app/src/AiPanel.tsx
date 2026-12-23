import { ReactNode, useEffect, useRef, useState } from "react";
import { ArrowRight, ArrowUp, Bot, Gauge, Undo2, Zap, Cpu, Check, FilePen, FileText, Gamepad2, Globe, MessageCircleQuestion, Pencil, CheckCircle2, Copy, FolderSearch, History, Loader2, MemoryStick, RotateCcw, ScanSearch, Search, Settings2, ShieldAlert, ShieldCheck, Sparkles, Square, Terminal, Wrench, X, XCircle } from "lucide-react";
import { Access, ago, AiEntry, AiPlan, AiState, AiTool, Ask, bytes, call, Cleanup, ExecResult, Offer, percent, Rule, useEvent } from "./api";
import { ACCESS, AgentMark, AgentPickers, AgentProblem, AGENTS, Limits, problem, useAccessConfirm, useAgents } from "./agents";
import { useNav, useSettings } from "./App";
import { openDraft } from "./pages/Profiles";
import { askProfile, WHY } from "./ProfileSwitch";
import { RuleText } from "./pages/Rules";
import { useT } from "./i18n";
import { KIND } from "./pages/Candidates";
import { PillMenu, Seg, useUi } from "./ui";

/** Atlas's own tools, by the end of the name each agent gives them. */
const TOOL: Record<string, [string, ReactNode]> = {
  overview: ["Vue d'ensemble consultée", <Search size={12} />],
  list_cleanups: ["Suggestions de nettoyage lues", <ScanSearch size={12} />],
  list_processes: ["Programmes en cours examinés", <Cpu size={12} />],
  history: ["Historique consulté", <History size={12} />],
  find_dev_caches: ["Caches de dev analysés", <FolderSearch size={12} />],
  find_duplicates: ["Doublons recherchés", <Copy size={12} />],
};

/** One click: label, what is sent, icon. */
const QUICK: [string, string, ReactNode][] = [
  ["Libérer la RAM", "Libère de la RAM sans rien casser", <MemoryStick size={16} />],
  ["Soulager le processeur", "Soulage le processeur : ralentis ce qui le charge sans fermer mes apps", <Cpu size={16} />],
  ["Session de jeu", "Prépare le PC pour une session de jeu", <Gamepad2 size={16} />],
  ["Pourquoi ça rame ?", "Pourquoi mon PC rame ? Regarde maintenant et la dernière heure", <Gauge size={16} />],
];
const PROMPTS: [string, ReactNode][] = [
  ["Fais une analyse complète et corrige ce qui ne va pas", <Sparkles size={14} />],
  ["Quels caches de dev ne servent plus ?", <FolderSearch size={14} />],
  ["Vide le cache WSL tout seul quand la RAM est pleine", <Zap size={14} />],
  ["Cherche les doublons dans mon dossier utilisateur", <Copy size={14} />],
];

type Status = { state: "running" | "done" | "failed" | "declined"; freed?: number; error?: string; undo?: ExecResult["undo"] };
const LEVEL: Record<Offer["level"], [string, string, ReactNode]> = {
  safe: ["good", "Sûr", <ShieldCheck size={11} />],
  risky: ["warn", "À vérifier", <Wrench size={11} />],
  sensitive: ["bad", "Sensible", <ShieldAlert size={11} />],
};

const EVT = "devres-ask-ai";
/** Opens the panel and sends this question. */
export function AskAi({ q, small }: { q: string; small?: boolean }) {
  const t = useT();
  return <button className={`btn ${small ? "sm" : ""} ask-ai`} onClick={() => dispatchEvent(new CustomEvent(EVT, { detail: q }))}><Sparkles size={14} />{t("Demander à l'IA")}</button>;
}

/** The little Markdown models write anyway: **bold**, `code`, "- " lists, "#" headings. */
function Md({ text }: { text: string }) {
  const inline = (l: string) => l.split(/(\*\*[^*]+\*\*|`[^`]+`)/g).map((p, i) =>
    p.startsWith("**") && p.endsWith("**") && p.length > 4 ? <b key={i}>{p.slice(2, -2)}</b>
    : p.startsWith("`") && p.endsWith("`") && p.length > 2 ? <code key={i}>{p.slice(1, -1)}</code> : p);
  const blocks: ReactNode[] = [];
  let list: ReactNode[] = [];
  const flush = () => { if (list.length) blocks.push(<ul key={blocks.length}>{list}</ul>); list = []; };
  let code: string[] | null = null;
  for (const raw of text.split("\n")) {
    const l = raw.trim();
    if (l.startsWith("```")) {
      if (code) { blocks.push(<pre key={blocks.length}>{code.join("\n")}</pre>); code = null; }
      else { flush(); code = []; }
      continue;
    }
    if (code) { code.push(raw); continue; }
    const item = l.match(/^(?:[-*•]|\d+[.)])\s+(.*)/);
    if (item) { list.push(<li key={list.length}>{inline(item[1])}</li>); continue; }
    flush();
    if (!l) continue;
    const h = l.match(/^#{1,4}\s+(.*)/);
    blocks.push(h ? <p key={blocks.length}><b>{inline(h[1])}</b></p> : <p key={blocks.length}>{inline(l)}</p>);
  }
  flush();
  if (code) blocks.push(<pre key={blocks.length}>{(code as string[]).join("\n")}</pre>); // still being written
  return <>{blocks}</>;
}

/** Atlas actions the agent runs: what the access allows goes at once, the rest waits here. */
function PlanCard({ id, plan }: { id: string; plan: AiPlan }) {
  const t = useT();
  const { confirm, toast } = useUi();
  // the user's picks among items that wait for approval; sensitive ones are opt-in
  const [sel, setSel] = useState<Set<string>>(() => new Set(plan.items.filter((o) => o.confirm && o.level !== "sensitive").map((o) => o.id)));
  const [undone, setUndone] = useState<string[]>([]);
  const [sent, setSent] = useState(false);
  const status: Record<string, Status> = Object.fromEntries([
    ...plan.running.map((i) => [i, { state: "running" }]),
    ...plan.results.map((r) => [r.id, r.declined || undone.includes(r.id) ? { state: "declined" } : r.ok ? { state: "done", freed: r.measured ?? r.estimated ?? 0, undo: r.undo } : { state: "failed", error: r.error }]),
  ]);
  const settled = !plan.waiting || sent;
  const waiting = plan.items.filter((o) => o.confirm && !status[o.id]);
  const chosen = waiting.filter((o) => sel.has(o.id));
  const gain = chosen.reduce((a, o) => a + o.gain, 0);
  const freed = Object.values(status).reduce((a, s) => a + (s.state === "done" ? s.freed ?? 0 : 0), 0);
  const answer = (ids: string[]) => { setSent(true); return call("ai_answer", { id, answer: { allow: ids.length > 0, ids } }); };
  const run = async () => {
    const sensitive = chosen.filter((o) => o.level === "sensitive");
    if (sensitive.length && !(await confirm({
      title: sensitive.length > 1 ? t("Lancer {n} actions sensibles ?", { n: sensitive.length }) : t("Lancer cette action sensible ?"), danger: true, confirm: t("Lancer"),
      body: t("Ces actions suppriment des données, coupent une app sans enregistrer ou arrêtent WSL."),
      steps: sensitive.map((o) => `${t(KIND[o.kind]?.[0] ?? o.kind)} : ${o.label} — ${bytes(o.gain)}`),
    }))) return;
    await answer(chosen.map((o) => o.id));
  };
  const undo = async (o: Offer, to: string) => {
    try { await call("set_priority", { name: (o.action as { name: string }).name, to }); setUndone((l) => [...l, o.id]); }
    catch (e) { toast(false, `${t("Erreur")} : ${String(e)}`); }
  };
  const total = plan.items.reduce((a, o) => a + o.gain, 0);
  const toggle = (id: string, v: boolean) => setSel((s) => { const n = new Set(s); if (v) n.add(id); else n.delete(id); return n; });

  return (
    <div className="ai-plan">
      <div className="ai-plan-head">
        <div className="icon-chip"><Sparkles size={15} /></div>
        <div className="grow">
          <b>{plan.waiting ? t("Actions à valider") : t("Actions d'Atlas")}</b>
          <span>{plan.items.length ? (total ? t("{n} actions · jusqu'à {g}", { n: plan.items.length, g: bytes(total) }) : t("{n} actions", { n: plan.items.length })) : t("Aucune action applicable")}</span>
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
                  <span className="ai-gain">{o.action.type !== "priority" ? bytes(st?.state === "done" ? st.freed : o.gain) : o.cpu ? `${percent(o.cpu)} CPU` : ""}</span>
                </span>
                <span className="ai-item-sub">
                  <span className={`badge ${cls}`}>{icon}{t(label)}</span>
                  <span className="ellipsis">{t(KIND[o.kind]?.[0] ?? o.kind)}{o.resource === "ram" ? " · RAM" : ""}</span>
                  {st?.undo && <button type="button" className="btn ghost sm ai-undo" onClick={(e) => { e.preventDefault(); undo(o, st.undo!); }}><Undo2 size={13} />{t("Annuler")}</button>}
                  {!o.confirm && !st && <span className="badge acc">{t("auto")}</span>}
                </span>
                {o.reason && <span className="ai-reason">{o.reason}</span>}
                {st?.state === "failed" && <span className="ai-reason err">{st.error && WHY[st.error] ? t(WHY[st.error]) : st.error}</span>}
                {st?.state === "declined" && <span className="ai-reason">{o.confirm ? t("Refusé") : t("Annulé")}</span>}
              </span>
            </label>
          );
        })}
      </div>
      {waiting.length > 0 && !settled ? (
        <div className="ai-plan-foot">
          <button className="btn ghost sm" onClick={() => answer([])}>{t("Tout refuser")}</button>
          <span className="grow" />
          <button className={`btn sm ${chosen.some((o) => o.level === "sensitive") ? "danger solid" : "primary"}`} disabled={!chosen.length} onClick={run}>
            <Check size={14} />{chosen.length ? (gain ? t("Lancer {n} · {g}", { n: chosen.length, g: bytes(gain) }) : t("Lancer {n}", { n: chosen.length })) : t("Rien de sélectionné")}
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
              <span className={`ai-src ${c.source}`}>{c.source === "mcp" ? "MCP" : c.source === "ai" ? t("IA") : c.source === "auto" ? "Auto" : "App"}</span>
              <span className="grow" style={{ minWidth: 0 }}>
                <span className="ellipsis name" title={c.label} style={{ display: "block" }}>{c.label}</span>
                <span className="muted" style={{ fontSize: 11.5 }}>{t(KIND[c.kind]?.[0] ?? c.kind)} · {t("il y a {t}", { t: ago(c.ts) })}</span>
              </span>
              {c.gain > 0 && <span className="num">{bytes(c.gain)}</span>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** An automatic task drafted by the assistant: kept only if the user saves it. */
function RuleCard({ ev, save, show }: { ev: { summary: string; rule: Rule }; save: () => Promise<void>; show: () => void }) {
  const t = useT();
  const [saved, setSaved] = useState(false);
  return (
    <div className="ai-plan">
      <div className="ai-plan-head"><div className="icon-chip"><Zap size={15} /></div><div className="grow"><b>{t("Tâche automatique proposée")}</b><span>{saved ? t("Active dès maintenant.") : t("Rien n'est enregistré ni lancé.")}</span></div></div>
      <p className="ai-plan-sum"><b><RuleText rule={ev.rule} /></b></p>
      {ev.summary && <p className="ai-plan-sum">{ev.summary}</p>}
      <div className="ai-plan-foot"><span className="grow" />{saved
        ? <button className="btn sm" onClick={show}>{t("Voir mes tâches")}<ArrowRight size={14} /></button>
        : <button className="btn sm primary" onClick={() => save().then(() => setSaved(true))}><Check size={14} />{t("Activer")}</button>}</div>
    </div>
  );
}

const ACT: Record<string, ReactNode> = { command: <Terminal size={13} />, edit: <FilePen size={13} />, read: <FileText size={13} />, search: <Search size={13} />, web: <Globe size={13} /> };

/** One thing the agent did: a command, a file, a page. Opens on what it gave back. */
function Step({ d }: { d: AiTool }) {
  const t = useT();
  const own = Object.keys(TOOL).find((k) => new RegExp(`(^|[^a-z])${k}$`).test(d.tool));
  const body = [...(d.diffs ?? []).map((x) => x.diff), d.output].filter(Boolean).join("\n\n");
  const line = <>
    {d.status === "running" ? <Loader2 size={13} className="spin" /> : d.status === "failed" ? <XCircle size={13} color="var(--bad)" /> : own ? TOOL[own][1] : ACT[d.act] ?? <Wrench size={13} />}
    <span className={own ? "" : "mono"}>{own ? t(TOOL[own][0]) : d.title || d.tool}</span>
  </>;
  if (own || !body) return <div className="ai-step"><div className="ai-step-h" title={d.title}>{line}</div></div>;
  return <details className="ai-step"><summary className="ai-step-h">{line}</summary><pre>{d.act === "command" ? `$ ${d.title}\n` : ""}{body}</pre></details>;
}

/** The agent waits: may it run this? */
function AskCard({ ask }: { ask: Ask }) {
  const t = useT();
  const [sent, setSent] = useState(false);
  const say = (allow: boolean, always = false) => { setSent(true); call("ai_answer", { id: ask.id, answer: { allow, always } }); };
  return (
    <div className="ai-plan ask">
      <div className="ai-plan-head"><div className="icon-chip">{ACT[ask.act] ?? <Wrench size={15} />}</div><div className="grow">
        <b>{ask.kind === "plan" ? t("Valider ce plan ?") : ask.act === "command" ? t("Lancer cette commande ?") : ask.act === "edit" ? t("Modifier ces fichiers ?") : t("Autoriser cette action ?")}</b><span>{ask.tool}</span></div></div>
      <pre className="ai-ask">{ask.detail || ask.paths.join("\n") || ask.tool}</pre>
      <div className="ai-plan-foot">
        <button className="btn ghost sm" disabled={sent} onClick={() => say(false)}>{t("Refuser")}</button><span className="grow" />
        {ask.kind === "permission" && <button className="btn sm" disabled={sent} title={t("Exactement la même demande, dans cette conversation")} onClick={() => say(true, true)}>{t("Toujours")}</button>}
        <button className="btn sm primary" disabled={sent} onClick={() => say(true)}><Check size={14} />{t("Autoriser")}</button>
      </div>
    </div>
  );
}

/** The agent waits: which one does the user want? */
function QuestionCard({ ask }: { ask: Ask }) {
  const t = useT();
  const [sent, setSent] = useState(false);
  const [picks, setPicks] = useState<Record<string, string[]>>({});
  const [free, setFree] = useState<Record<string, string>>({});
  const list = ask.questions ?? [];
  const of = (q: string) => (free[q]?.trim() ? [...(list.find((x) => x.question === q)?.multiSelect ? picks[q] ?? [] : []), free[q].trim()] : picks[q] ?? []);
  const say = (allow: boolean) => { setSent(true); call("ai_answer", { id: ask.id, answer: { allow, answers: Object.fromEntries(list.map((q) => [q.question, of(q.question)])) } }); };
  return (
    <div className="ai-plan ask">
      <div className="ai-plan-head"><div className="icon-chip"><MessageCircleQuestion size={15} /></div><div className="grow"><b>{t("L'agent a une question")}</b></div></div>
      {list.map((q) => (
        <fieldset key={q.question} className="ai-q" disabled={sent}>
          <legend>{q.question}</legend>
          {q.options?.map((o) => {
            const on = (picks[q.question] ?? []).includes(o.label);
            return <button key={o.label} type="button" aria-pressed={on} className={on ? "on" : ""} onClick={() => setPicks((p) => ({ ...p, [q.question]: q.multiSelect ? (on ? p[q.question].filter((x) => x !== o.label) : [...(p[q.question] ?? []), o.label]) : [o.label] }))}>
              <b>{o.label}</b>{o.description && <span>{o.description}</span>}</button>;
          })}
          <input className="input" aria-label={t("Autre réponse…")} placeholder={t("Autre réponse…")} value={free[q.question] ?? ""} onChange={(e) => setFree((f) => ({ ...f, [q.question]: e.target.value }))} />
        </fieldset>
      ))}
      <div className="ai-plan-foot"><button className="btn ghost sm" disabled={sent} onClick={() => say(false)}>{t("Passer")}</button><span className="grow" />
        <button className="btn sm primary" disabled={sent || list.some((q) => !of(q.question).length)} onClick={() => say(true)}><Check size={14} />{t("Répondre")}</button></div>
    </div>
  );
}

const IDLE: AiState = { state: "", asks: [], context: 0, context_window: null };

/** Floating AI button (bottom right) and its side panel: chat with the agent, what it does, what it asks, journal. */
export default function AiPanel() {
  const t = useT();
  const nav = useNav();
  const { settings, update } = useSettings();
  const { confirm, toast } = useUi();
  const mayGive = useAccessConfirm();
  const agent = settings.ai.agent;
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState<"chat" | "journal">("chat");
  const [entries, setEntries] = useState<AiEntry[]>([]);
  const [chat, setChat] = useState(IDLE);
  const [own, setOwn] = useState<Access | null>(null); // access of this conversation
  const [text, setText] = useState("");
  const agents = useAgents(open);
  const scroller = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const busy = chat.state !== "";
  const access = own ?? settings.ai.access;
  const trouble = agents.error || agents.info[agent]?.error || "";

  // the conversation lives in the backend: the window (and this state) is rebuilt when reopened from the tray
  const load = () => call<AiState & { entries: AiEntry[]; access: Access }>("ai_state").then(({ entries, access, ...s }) => { setEntries(entries); setChat(s); setOwn(entries.length ? access : null); });
  useEffect(() => { load(); }, []);
  useEvent<AiState>("ai-state", setChat);
  useEvent<Access>("ai-access", setOwn);
  useEvent("ai-reset", () => { setEntries([]); setChat(IDLE); setOwn(null); });
  useEvent<AiEntry>("ai-entry", (e) => setEntries((l) => (l.some((x) => x.key === e.key) ? l.map((x) => (x.key === e.key ? e : x)) : [...l, e])));
  // follow what is written, unless the user scrolled up to read
  useEffect(() => {
    const s = scroller.current;
    if (s && (s.scrollHeight - s.scrollTop - s.clientHeight < 240 || entries[entries.length - 1]?.kind === "user")) s.scrollTo({ top: s.scrollHeight });
  }, [entries, chat, tab, open]);
  useEffect(() => { if (open && tab === "chat") input.current?.focus(); }, [open, tab]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape" && open && !document.querySelector(".overlay, .ai-panel .pmenu-list")) setOpen(false); };
    document.addEventListener("keydown", esc);
    return () => document.removeEventListener("keydown", esc);
  }, [open]);

  const send = async (q: string) => {
    if (!q.trim() || busy) return;
    setText("");
    try { await call("ai_send", { text: q }); }
    catch (e) { setText(q); toast(false, `${t("Erreur")} : ${String(e)}`); }
  };
  // "Ask the AI" on a page: sent at once, or left in the field when it cannot be
  useEffect(() => {
    const ask = (e: Event) => {
      const q = (e as CustomEvent<string>).detail;
      setOpen(true);
      setTab("chat");
      if (!trouble && !busy) send(q); else setText(q);
    };
    addEventListener(EVT, ask);
    return () => removeEventListener(EVT, ask);
  });
  // another agent knows nothing of this conversation
  const change = async () => {
    if (!entries.length) return true;
    if (!(await confirm({ title: t("Changer d'agent ?"), body: t("Une nouvelle conversation commence : l'autre agent ne connaît pas celle-ci."), confirm: t("Changer") }))) return false;
    await call("ai_reset");
    return true;
  };
  const give = async (a: Access) => { if (a !== access && (await mayGive(a))) call("ai_access", { access: a }); };
  const goSettings = () => { location.hash = "ai"; nav("settings"); setOpen(false); };

  const show = (e: AiEntry) =>
    e.kind === "user" ? <div key={e.key} className="ai-msg user">{e.data.text}</div>
    : e.kind === "text" ? <div key={e.key} className="ai-msg md"><Md text={e.data.text} /></div>
    : e.kind === "error" ? <div key={e.key} className="ai-msg error"><XCircle size={15} style={{ flex: "none" }} /><span>{problem(e.data.text, t)}</span></div>
    : e.kind === "notice" ? <div key={e.key} className="ai-notice">{e.data.code === "compacted" ? t("Conversation résumée pour continuer") : `${t("Nouvel essai…")} ${e.data.text ?? ""}`}</div>
    // these show their own card
    : e.kind === "tool" ? (/(execute_actions|propose_\w+|^ToolSearch)$/.test(e.data.tool) && e.data.status !== "failed" ? null : <Step key={e.key} d={e.data} />)
    : e.kind === "plan" ? <PlanCard key={e.key} id={e.key} plan={e.data} />
    : e.kind === "profile" ? (
      <div key={e.key} className="ai-plan">
        <div className="ai-plan-head"><div className="icon-chip"><Gamepad2 size={15} /></div><div className="grow"><b>{t("Profil proposé : {name}", { name: e.data.profile.name })}</b><span>{t("Rien n'est enregistré ni lancé.")}</span></div></div>
        {e.data.summary && <p className="ai-plan-sum">{e.data.summary}</p>}
        <div className="ai-plan-foot"><span className="grow" /><button className="btn sm primary" onClick={() => { nav("profiles"); openDraft(e.data.profile); setOpen(false); }}><Pencil size={14} />{t("Vérifier et enregistrer")}</button></div>
      </div>
    )
    : e.kind === "switch" ? (
      <div key={e.key} className="ai-plan">
        <div className="ai-plan-head"><div className="icon-chip"><Gamepad2 size={15} /></div><div className="grow"><b>{e.data.name ? t("Passer au profil {name}", { name: e.data.name }) : t("Quitter le profil actif")}</b><span>{t("Rien ne change avant votre accord.")}</span></div></div>
        <div className="ai-plan-foot"><span className="grow" /><button className="btn sm primary" onClick={() => { askProfile(e.data.id); setOpen(false); }}>{t("Voir les étapes")}<ArrowRight size={14} /></button></div>
      </div>
    )
    : e.kind === "rule" ? <RuleCard key={e.key} ev={e.data} save={() => update({ rules: [...settings.rules, { ...e.data.rule, id: crypto.randomUUID() }] })} show={() => { location.hash = "auto"; nav("settings"); setOpen(false); }} /> : null;

  return (
    <>
      <button className={`ai-fab ${open ? "hide" : ""}`} onClick={() => setOpen(true)} title={t("Assistant IA")} aria-label={t("Assistant IA")}>
        {chat.state === "working" ? <Loader2 size={22} className="spin" /> : <Sparkles size={22} />}
      </button>
      <aside className={`ai-panel ${open ? "open" : ""}`} aria-hidden={!open} aria-label={t("Assistant IA")}>
        <header className="ai-head">
          <div className="ai-avatar mark"><AgentMark agent={agent} size={20} /></div>
          <div className="grow" style={{ minWidth: 0 }}>
            <b>{AGENTS[agent].name}</b>
            <span className="ellipsis"><Limits list={agents.info[agent]?.limits} /></span>
          </div>
          <button className="btn ghost sm icon" title={t("Nouvelle conversation")} onClick={() => call("ai_reset")} disabled={!entries.length}><RotateCcw size={15} /></button>
          <button className="btn ghost sm icon" title={t("Réglages de l'IA")} onClick={goSettings}><Settings2 size={15} /></button>
          <button className="btn ghost sm icon" title={t("Fermer")} onClick={() => setOpen(false)}><X size={16} /></button>
        </header>
        <div className="ai-bar">
          <Seg value={tab} onChange={setTab} options={[["chat", <><Bot size={14} />{t("Discussion")}</>], ["journal", <><History size={14} />{t("Journal")}</>]]} />
          <span className="grow" />
          <div className={`ai-access ${access}`}><PillMenu label={t("Accès")} value={access} onChange={give} options={(Object.keys(ACCESS) as Access[]).map((a) => ({ value: a, label: t(ACCESS[a][0]), hint: t(ACCESS[a][1]), icon: ACCESS[a][2] }))} /></div>
        </div>

        {tab === "journal" ? <div className="ai-body"><Journal /></div> : (
          <>
            <div className="ai-body" ref={scroller}>
              {trouble && <AgentProblem agent={agent} error={trouble} busy={agents.busy} refresh={agents.refresh} />}
              {entries.length === 0 && (
                <div className="ai-welcome">
                  <div className="ai-orb"><Sparkles size={26} /></div>
                  <b>{t("Que puis-je faire pour ce PC ?")}</b>
                  <p>{t("L'agent voit les mesures d'Atlas et peut agir sur Windows, WSL et Docker, selon l'accès choisi en haut.")}</p>
                  <div className="ai-quick">
                    {QUICK.map(([label, q, icon]) => <button key={label} disabled={!!trouble} onClick={() => send(t(q))}>{icon}{t(label)}</button>)}
                  </div>
                  <div className="ai-prompts">
                    {PROMPTS.map(([p, icon]) => <button key={p} className="ai-prompt" disabled={!!trouble} onClick={() => send(t(p))}>{icon}{t(p)}</button>)}
                  </div>
                </div>
              )}
              {entries.map(show)}
              {chat.asks.map((a) => (a.kind === "question" ? <QuestionCard key={a.id} ask={a} /> : <AskCard key={a.id} ask={a} />))}
              {chat.state === "working" && <div className="ai-thinking"><span /><span /><span />{t("L'agent travaille…")}</div>}
            </div>
            <form className="ai-compose" onSubmit={(e) => { e.preventDefault(); send(text); }}>
              <textarea ref={input} rows={1} value={text} placeholder={t("Demandez une analyse, un réglage, une réparation…")}
                onChange={(e) => { setText(e.target.value); e.target.style.height = "auto"; e.target.style.height = `${Math.min(120, e.target.scrollHeight)}px`; }}
                onKeyDown={(e) => { if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); send(text); } }} />
              <div className="ai-pick">
                <AgentPickers agents={agents} onAgent={change} />
                <span className="grow" />
                {busy ? <button className="btn danger icon" type="button" title={t("Arrêter")} aria-label={t("Arrêter")} onClick={() => call("ai_interrupt")}><Square size={14} /></button>
                  : <button className="btn primary icon" type="submit" disabled={!text.trim() || !!trouble} title={t("Envoyer")} aria-label={t("Envoyer")}><ArrowUp size={16} /></button>}
              </div>
            </form>
          </>
        )}
      </aside>
    </>
  );
}
