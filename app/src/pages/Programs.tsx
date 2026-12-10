import { ReactNode, useEffect, useMemo, useState } from "react";
import { AlertTriangle, AppWindow, ArrowDown, ArrowUp, ChevronRight, Clock, Download, FolderOpen, Info, Layers, Loader2, PackageX, RefreshCw, Ruler, Search, ShieldAlert, Sparkles, Store, Trash2, X } from "lucide-react";
import { bytes, call, date, duration, Program, ProgramsList, Reason, Risk, TreeNode, useEvent, WingetUpdate } from "../api";
import { useNav, useSettings } from "../App";
import { HUES } from "../filemap";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Seg, Stat, TreemapView, useRunner, useUi, useWork } from "../ui";

const DAY = 86400;
const now = () => Date.now() / 1000;
const RANK: Record<Risk, number> = { ok: 0, info: 1, warn: 2, danger: 3, critical: 4 };

type Uninstalled = { removed: boolean; gain: number; code: number | null; leftovers: { path: string; size: number }[] };

/** One sentence per warning code sent by programs.rs. */
function reasonText(t: ReturnType<typeof useT>, r: Reason): string {
  const n = r.n as number;
  switch (r.code) {
    case "no_remove": return t("L'éditeur interdit sa désinstallation.");
    case "system": return t("Composant système de Windows.");
    case "driver": return t("Pilote matériel : le retirer peut couper l'affichage, le son ou le réseau.");
    case "self": return t("C'est DevRes lui-même : désinstallez-le depuis les Paramètres de Windows.");
    case "webview2": return t("WebView2 affiche DevRes et beaucoup d'autres applications (Teams, Outlook…).");
    case "wsl": return n ? t("{n} distribution(s) WSL en dépendent : elles ne démarreront plus.", { n }) : t("Plus aucune distribution WSL ne pourra démarrer.");
    case "docker": { const [c, i, v] = r.n as number[]; return t("Docker Desktop emporte ses conteneurs ({c}), images ({i}) et volumes ({v}) : leurs données sont perdues.", { c, i, v }); }
    case "msvc": return t("La toolchain Rust (MSVC) utilise ses outils de compilation : cargo build échouera.");
    case "required": return t("{n} programme(s) en dépendent sans autre version installée pour prendre le relais.", { n });
    case "covered": return t("{n} programme(s) l'utilisent, mais une autre version installée peut prendre le relais.", { n });
    case "shared": return t("Composant partagé : d'autres programmes peuvent en dépendre sans que DevRes puisse le voir.");
    case "runtime": return t("Aucun programme détecté ne l'utilise, mais des outils en ligne de commande ou des scripts peuvent en avoir besoin.");
    case "children": return t("Inclut {n} mise(s) à jour ou composant(s), retirés avec lui.", { n });
    case "part_of": return t("Fait partie d'un autre programme : désinstallez plutôt le programme principal.");
    case "recent": return n ? t("Utilisé il y a {n} jour(s).", { n }) : t("Utilisé aujourd'hui.");
    case "no_uninstaller": return t("Aucun désinstalleur enregistré.");
    default: return r.code;
  }
}

export function RiskBadge({ p }: { p: Program }) {
  const t = useT();
  if (p.blocked) return <span className="badge bad" title={t("Composant critique : déblocable dans Paramètres › Programmes")}><ShieldAlert size={11} />{t("Bloqué")}</span>;
  if (p.risk === "critical") return <span className="badge bad"><ShieldAlert size={11} />{t("Critique")}</span>;
  if (p.risk === "danger") return <span className="badge bad"><AlertTriangle size={11} />{t("Risqué")}</span>;
  if (p.risk === "warn") return <span className="badge warn"><AlertTriangle size={11} />{t("Attention")}</span>;
  return null;
}

function Reasons({ list, min = "warn" }: { list: Reason[]; min?: Risk }) {
  const t = useT();
  const shown = [...list].filter((r) => RANK[r.level] >= RANK[min]).sort((a, b) => RANK[b.level] - RANK[a.level]);
  if (!shown.length) return null;
  return (
    <div className="pg-reasons">
      {shown.map((r, i) => (
        <div key={i} className={`pg-reason ${r.level}`}>{r.level === "warn" ? <Info size={15} /> : <AlertTriangle size={15} />}{reasonText(t, r)}</div>
      ))}
    </div>
  );
}

/** Uninstall flow shared by this page and the Cleanup page: warnings, confirmation, run, leftovers. */
export function useUninstall() {
  const t = useT();
  const { settings } = useSettings();
  const { confirm, toast } = useUi();
  const { run, busy } = useRunner();
  const cfg = settings.programs;

  const offerLeftovers = async (name: string, list: Uninstalled["leftovers"]) => {
    if (!list.length) return;
    const ok = await confirm({
      title: t("Des dossiers de {name} sont restés", { name }),
      body: t("Les envoyer à la Corbeille ? Vous pourrez les restaurer tant qu'elle n'est pas vidée."),
      steps: [...list.map((l) => `${l.path} — ${bytes(l.size)}`), ...(list.some((l) => /\\program files/i.test(l.path)) ? [t("Les dossiers de Program Files demandent les droits administrateur et sont supprimés définitivement (pas de Corbeille).")] : [])],
      confirm: t("Envoyer à la Corbeille"),
    });
    if (!ok) return;
    let freed = 0;
    for (const l of list) {
      try { await call("program_trash_leftover", { path: l.path }); freed += l.size; await call("log_cleanup", { kind: "program", label: l.path, gain: l.size }); }
      catch (e) { toast(false, `${l.path} : ${String(e)}`); }
    }
    if (freed) toast(true, t("Restes envoyés à la Corbeille · {n}", { n: bytes(freed) }));
  };

  const dialog = (list: Program[]) => {
    const worst = list.reduce((a, p) => Math.max(a, RANK[p.risk]), 0);
    const one = list.length === 1 ? list[0] : null;
    const steps: string[] = [];
    if (list.some((p) => p.source === "win32")) steps.push(cfg.quiet ? t("Désinstallation silencieuse quand l'éditeur le permet, sinon son désinstalleur s'ouvre.") : t("Le désinstalleur de l'éditeur s'ouvre : suivez ses étapes."));
    if (list.some((p) => p.scope === "machine")) steps.push(t("Windows demande les droits administrateur (UAC)."));
    if (list.some((p) => p.source === "store")) steps.push(t("Les applications du Store sont retirées pour votre compte, sans droits administrateur."));
    if (list.length > 1 && cfg.restore_point) steps.push(t("Un point de restauration système est créé avant (UAC)."));
    if (cfg.leftovers) steps.push(t("Ensuite, DevRes cherche les dossiers restés et vous propose de les mettre à la Corbeille."));
    const body: ReactNode = one ? (
      <>
        <Reasons list={one.reasons} />
        {one.used_by.length > 0 && (
          <p><b>{t("Utilisé par")} :</b> {one.used_by.slice(0, 8).map((u) => u.name).join(", ")}{one.used_by.length > 8 ? "…" : ""}</p>
        )}
        <p>{t("Taille : {s} · installé le {d}", { s: bytes(one.size), d: date(one.installed) })}</p>
      </>
    ) : (
      <>
        {list.filter((p) => RANK[p.risk] >= RANK.danger).map((p) => (
          <div key={p.key}><b>{p.name}</b><Reasons list={p.reasons} min="danger" /></div>
        ))}
        <p>{list.slice(0, 10).map((p) => p.name).join(", ")}{list.length > 10 ? t(" … et {n} autres", { n: list.length - 10 }) : ""}</p>
      </>
    );
    return {
      title: one ? t("Désinstaller {name} ?", { name: one.name }) : t("Désinstaller {n} programmes ?", { n: list.length }),
      body, steps, danger: true,
      ack: worst >= RANK.danger ? t("J'ai lu les avertissements, désinstaller quand même") : undefined,
      confirm: one ? t("Désinstaller") : t("Désinstaller {n}", { n: list.length }),
    };
  };

  const one = async (p: Program, onDone: () => void) => {
    const r = await run(p.key, async () => {
      try {
        const r = await call<Uninstalled>("program_uninstall", { key: p.key });
        if (!r.removed) {
          setTimeout(onDone, 20000); // a slow uninstaller may finish after the wait: look again
          throw new Error(t("le désinstalleur s'est fermé (code {c}) mais {name} est toujours installé : annulé, ou encore en cours. La liste se rafraîchit dans un instant.", { c: r.code ?? "?", name: p.name }));
        }
        return r;
      } finally { onDone(); }
    }, { confirm: dialog([p]), label: t("Désinstallation de {name}…", { name: p.name }), kind: "uninstall", progress: t("Le désinstalleur peut s'ouvrir ou demander l'autorisation (UAC). Ne fermez pas DevRes."), done: (r) => t("{name} désinstallé · {n} libérés", { name: p.name, n: bytes(r.gain) }) });
    if (r) offerLeftovers(p.name, r.leftovers); // after the progress popup, not over it
    return r;
  };

  const many = async (list: Program[], onDone: () => void) => {
    const r = await run("batch", async () => {
      if (list.length > 1 && cfg.restore_point) {
        try { await call("restore_point"); }
        catch (e) {
          const go = await confirm({ title: t("Point de restauration impossible"), body: `${String(e)}. ${t("La protection du système est peut-être désactivée. Continuer sans ?")}`, danger: true, confirm: t("Continuer") });
          if (!go) throw new Error(t("annulé"));
        }
      }
      let freed = 0, removed = 0;
      const failed: string[] = [];
      const left: Uninstalled["leftovers"] = [];
      for (const p of list) {
        try {
          const r = await call<Uninstalled>("program_uninstall", { key: p.key });
          if (r.removed) { removed++; freed += r.gain; left.push(...r.leftovers); } else failed.push(p.name);
        } catch { failed.push(p.name); }
      }
      onDone();
      if (!removed) throw new Error(t("aucun programme n'a été désinstallé"));
      return { freed, removed, failed, left };
    }, {
      confirm: dialog(list), label: t("Désinstallation de {n} programmes…", { n: list.length }), kind: "uninstall-batch", progress: t("Les désinstalleurs s'ouvrent l'un après l'autre. Ne fermez pas DevRes."),
      done: (r) => r.failed.length ? t("{n} désinstallés · {s} libérés · toujours là : {f}", { n: r.removed, s: bytes(r.freed), f: r.failed.join(", ") }) : t("{n} désinstallés · {s} libérés", { n: r.removed, s: bytes(r.freed) }),
    });
    if (r) offerLeftovers(t("ces programmes"), r.left);
    return r;
  };

  /** From a cleanup suggestion: the program is looked up in the last list. */
  const fromKey = async (key: string, onDone: () => void) => {
    const l = await call<ProgramsList | null>("programs_list", { refresh: false });
    const p = l?.items.find((x) => x.key === key);
    if (!p) { toast(false, t("Programme introuvable : rafraîchissez la page Programmes.")); return; }
    return one(p, onDone);
  };

  return { one, many, fromKey, busy };
}

type SortKey = "name" | "size" | "installed" | "last_used";
type Filter = "all" | "unused" | "runtimes" | "store";

const lastLabel = (t: ReturnType<typeof useT>, p: Program, since: number | null) =>
  p.last_used ? t("il y a {t}", { t: duration(now() - p.last_used) }) : since ? t("jamais vu") : "—";

export type ProgIcon = { src: string; color: string | null };

/** The program's colour: its logo's, toned so white labels stay readable; else a stable hue from its name. */
export function tint(p: Program, icon?: ProgIcon) {
  if (icon?.color) return `oklch(from ${icon.color} 0.6 clamp(0.09, c, 0.16) h)`;
  let h = 0;
  for (const ch of p.name) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return `oklch(${[0.6, 0.5, 0.67][h % 3]} 0.13 ${HUES[h % HUES.length]})`;
}

function Logo({ p, icon, color }: { p: Program; icon?: ProgIcon; color: string }) {
  return (
    <span className="pg-logo" style={{ ["--c" as string]: color }}>
      {icon ? <img src={icon.src} alt="" draggable={false} /> : <b>{p.name.trim().charAt(0).toUpperCase()}</b>}
    </span>
  );
}

function Row({ p, since, checked, onCheck, onOpen, reload, icon, ratio }: {
  p: Program; since: number | null; checked: boolean; onCheck: (v: boolean) => void; onOpen: () => void; reload: () => void;
  icon?: ProgIcon; ratio: number;
}) {
  const color = tint(p, icon);
  const t = useT();
  const { one, busy } = useUninstall();
  const { SRC, INST } = labels(t);
  return (
    <div className={`pg-row ${checked ? "sel" : ""}`} id={`pg-${p.key}`}>
      <input type="checkbox" checked={checked} disabled={p.blocked} onChange={(e) => onCheck(e.target.checked)} aria-label={p.name} />
      <div className="pg-who" onClick={onOpen}>
        <Logo p={p} icon={icon} color={color} />
        <div style={{ minWidth: 0 }}>
          <div className="name"><span className="ellipsis" title={p.name}>{p.name}</span><RiskBadge p={p} />
            {p.source === "store" && <span className="badge"><Store size={11} />Store</span>}
            {p.runtime && <span className="badge acc">{p.runtime === "driver" ? t("Pilote") : t("Composant partagé")}</span>}
          </div>
          <div className="sub">{[p.publisher, p.version].filter(Boolean).join(" · ") || "—"}</div>
        </div>
      </div>
      <div className={`num r ${p.size_measured ? "" : "est"}`} title={p.size_measured ? t("taille mesurée") : t("estimation de l'installeur")}>
        {p.size ? (p.size_measured ? "" : "~ ") + bytes(p.size) : "—"}
        {p.size > 0 && <div className="pg-sizebar"><i style={{ width: `${Math.max(3, ratio * 100)}%`, background: color }} /></div>}
      </div>
      <div className="num" title={INST[p.installed_src]}>{date(p.installed)}</div>
      <div className="num" title={p.last_used_src ? SRC[p.last_used_src] : undefined}>{lastLabel(t, p, since)}</div>
      <div className="row r" style={{ gap: 6 }}>
        <button className="btn ghost sm icon" title={t("Détails")} onClick={onOpen}><Info size={15} /></button>
        <button className="btn sm danger" disabled={p.blocked || busy === p.key} title={p.blocked ? t("Composant critique : déblocable dans Paramètres › Programmes") : undefined} onClick={() => one(p, reload)}>
          <BusyIcon on={busy === p.key} icon={<PackageX size={14} />} />{t("Désinstaller")}
        </button>
      </div>
    </div>
  );
}

const labels = (t: ReturnType<typeof useT>) => ({
  SRC: { devres: t("vu en cours d'exécution par DevRes"), userassist: t("lancé depuis le menu Démarrer ou l'Explorateur"), prefetch: t("Prefetch de Windows") } as Record<string, string>,
  INST: { registry: t("date de l'installeur"), key: t("approximatif : dernière modification de l'entrée"), store: t("Microsoft Store") } as Record<string, string>,
});

/** Everything known about one program, in a popup. */
function ProgramDialog({ p, icon, since, busy, measuring, update, updating, onClose, onUninstall, onMeasure, onUpdate }: {
  p: Program; icon?: ProgIcon; since: number | null; busy: boolean; measuring: boolean; update?: WingetUpdate; updating: boolean; onClose: () => void; onUninstall: () => void; onMeasure: () => void; onUpdate: () => void;
}) {
  const t = useT();
  const color = tint(p, icon);
  const { SRC, INST } = labels(t);
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    addEventListener("keydown", k);
    return () => removeEventListener("keydown", k);
  }, [onClose]);
  const fact = (k: string, v: ReactNode, hint?: string) => <div><b>{k}</b>{v}{hint && <small>{hint}</small>}</div>;
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal pg-modal" role="dialog" aria-modal="true" aria-label={p.name}>
        <div className="pg-mh">
          <Logo p={p} icon={icon} color={color} />
          <div style={{ minWidth: 0 }}>
            <h3>{p.name}</h3>
            <div className="sub">{[p.publisher, p.version].filter(Boolean).join(" · ") || "—"}</div>
            <div className="row" style={{ gap: 6, marginTop: 6, flexWrap: "wrap" }}>
              <RiskBadge p={p} />
              {p.source === "store" && <span className="badge"><Store size={11} />Store</span>}
              {p.runtime && <span className="badge acc">{p.runtime === "driver" ? t("Pilote") : t("Composant partagé")}</span>}
            </div>
          </div>
          <button className="btn ghost sm icon" aria-label={t("Fermer")} onClick={onClose}><X size={16} /></button>
        </div>
        <div className="pg-body">
          {update && (
            <div className="pg-upd">
              <Download size={18} />
              <div><b>{t("Mise à jour disponible")}</b><span>{update.version} → {update.available}</span></div>
              <button className="btn primary sm" disabled={updating} onClick={onUpdate}><BusyIcon on={updating} icon={<Download size={14} />} />{t("Mettre à jour")}</button>
            </div>
          )}
          <div className="pg-facts">
            {fact(t("Taille"), p.size ? (p.size_measured ? "" : "~ ") + bytes(p.size) : "—", p.size_measured ? t("taille mesurée") : t("estimation de l'installeur"))}
            {fact(t("Installé le"), date(p.installed), INST[p.installed_src])}
            {fact(t("Dernière utilisation"), p.last_used ? date(p.last_used) : since ? t("jamais vu") : t("inconnue"),
              p.last_used ? SRC[p.last_used_src ?? ""] : since ? t("depuis le {d}", { d: date(since) }) : undefined)}
            {fact(t("Désinstallation"), p.source === "store" ? t("Store") : p.scope === "machine" ? t("tous les utilisateurs") : t("votre compte"),
              p.source === "store" ? t("sans droits administrateur") : [p.scope === "machine" && t("droits administrateur"), p.msi && "MSI"].filter(Boolean).join(" · ") || undefined)}
          </div>
          {p.reasons.some((r) => RANK[r.level] >= RANK.warn) && <Reasons list={p.reasons} />}
          <div className="pg-sec">
            <b>{t("Dossier")}</b>
            {p.location ? (
              <div className="row" style={{ gap: 6 }}>
                <span className="mono ellipsis" title={p.location}>{p.location}</span>
                <button className="btn ghost sm icon" title={t("Ouvrir le dossier")} onClick={() => call("open_path", { path: p.location })}><FolderOpen size={14} /></button>
                <button className="btn ghost sm icon" title={t("Mesurer la taille réelle")} disabled={measuring} onClick={onMeasure}><BusyIcon on={measuring} icon={<Ruler size={14} />} /></button>
              </div>
            ) : <span className="muted">{t("inconnu")}</span>}
          </div>
          {p.used_by.length > 0 && (
            <div className="pg-sec"><b>{t("Utilisé par")}</b><ul>{p.used_by.map((u) => <li key={u.key}>{u.name} {!u.strict && <span className="muted">({t("autre version disponible")})</span>}</li>)}</ul></div>
          )}
          {p.depends_on.length > 0 && <div className="pg-sec"><b>{t("Dépend de")}</b><ul>{p.depends_on.map((d) => <li key={d.key}>{d.name}</li>)}</ul></div>}
          {p.uninstall && p.source === "win32" && <div className="pg-sec"><b>{t("Commande")}</b><span className="mono" style={{ wordBreak: "break-all" }}>{p.uninstall}</span></div>}
        </div>
        <div className="foot">
          <button className="btn ghost" onClick={onClose}>{t("Fermer")}</button>
          {update && <button className="btn primary" disabled={updating} onClick={onUpdate}><BusyIcon on={updating} icon={<Download size={15} />} />{t("Mettre à jour")}</button>}
          <button className="btn danger solid" disabled={p.blocked || busy} title={p.blocked ? t("Composant critique : déblocable dans Paramètres › Programmes") : undefined} onClick={onUninstall}>
            <BusyIcon on={busy} icon={<PackageX size={15} />} />{t("Désinstaller")}
          </button>
        </div>
      </div>
    </div>
  );
}

/** One continuous bar: the parts blend into each other instead of being separate bars. */
function Gauge({ parts }: { parts: [number, string][] }) {
  const list = parts.filter(([n]) => n > 0);
  const total = list.reduce((a, [n]) => a + n, 0);
  if (!total) return null;
  let acc = 0;
  const stops = list.map(([n, c]) => { const mid = ((acc + n / 2) / total) * 100; acc += n; return `${c} ${mid.toFixed(1)}%`; });
  return <div className="pg-gauge" style={{ background: list.length === 1 ? list[0][1] : `linear-gradient(90deg, ${stops.join(", ")})` }} />;
}

/** "2.49.0" → "2.56.1": major | minor | patch. */
function bump(from: string, to: string): "major" | "minor" | "patch" {
  const f = from.split(/\D+/).filter(Boolean).map(Number), n = to.split(/\D+/).filter(Boolean).map(Number);
  if ((n[0] ?? 0) !== (f[0] ?? 0)) return "major";
  if ((n[1] ?? 0) !== (f[1] ?? 0)) return "minor";
  return "patch";
}

/** One dashboard tile: tinted icon, big figure, a visual, then a few items. */
function Tile({ tone, icon, title, value, hint, action, visual, children, more }: {
  tone: string; icon: ReactNode; title: string; value: ReactNode; hint: ReactNode; action?: ReactNode; visual?: ReactNode; children: ReactNode; more?: ReactNode;
}) {
  return (
    <section className={`card pg-tile ${tone}`}>
      <div className="pg-tile-head">
        <span className="pg-tile-ic">{icon}</span>
        <span className="pg-tile-title">{title}</span>
        <span style={{ marginLeft: "auto" }}>{action}</span>
      </div>
      <div className="pg-tile-value">{value}<small>{hint}</small></div>
      {visual}
      <div className="pg-items">{children}</div>
      {more}
    </section>
  );
}

/** A tile item: logo, name and detail (click = open the program), a figure, then one labelled action. */
function Item({ p, icon, name, sub, value, ratio, onOpen, action, wrap }: {
  wrap?: boolean; p?: Program; icon?: ProgIcon; name: string; sub?: ReactNode; value?: ReactNode; ratio?: number; onOpen?: () => void; action?: ReactNode;
}) {
  const color = p ? tint(p, icon) : "var(--s1)";
  return (
    <div className="pg-item">
      <button className="pg-item-main" onClick={onOpen} disabled={!onOpen} title={name}>
        {p ? <Logo p={p} icon={icon} color={color} /> : <span className="pg-logo"><Layers size={16} /></span>}
        <span className="pg-item-text">
          <span className="pg-item-name">{name}</span>
          {(sub || value != null) && <span className={`pg-item-sub ${wrap ? "wrap" : ""}`}>{value != null && <b>{value}</b>}{value != null && sub && <span>·</span>}{typeof sub === "string" ? <span>{sub}</span> : sub}</span>}
          {ratio != null && <span className="pg-bar"><i style={{ width: `${Math.max(3, ratio * 100)}%`, background: color }} /></span>}
        </span>
      </button>
      {action}
    </div>
  );
}

const byName = (items: Program[], n: string) => { const l = n.toLowerCase(); return items.find((p) => p.name.toLowerCase() === l) ?? items.find((p) => p.name.toLowerCase().startsWith(l) || l.startsWith(p.name.toLowerCase())); };

type Wg = { ts: number; data: WingetUpdate[] } | null;

/** winget state shared by the tiles and the program popup. */
function useWinget() {
  const t = useT();
  const enabled = useSettings().settings.programs.winget;
  const { run, busy } = useRunner();
  const [wg, setWg] = useState<Wg>(null);
  const load = () => call<Wg>("get_scan", { key: "winget" }).then(setWg);
  useEffect(() => { if (enabled) load(); }, [enabled]);
  const check = () => run("wg", () => call<WingetUpdate[]>("winget_check"), { label: t("Recherche des mises à jour…"), kind: "winget-check", done: (d) => { setWg({ ts: now(), data: d }); return d.length ? t("{n} mise(s) à jour disponible(s)", { n: d.length }) : t("Tout est à jour"); } });
  const upgrade = (u: WingetUpdate) => run(u.id,
    // the backend re-checks the list after winget ran: it is the truth, success or not
    async () => { try { return await call<string>("winget_upgrade", { id: u.id }); } finally { load(); } }, {
      label: t("Mise à jour de {name}…", { name: u.name }), kind: "winget-upgrade", progress: t("winget télécharge et installe : cela peut prendre quelques minutes. Ne fermez pas DevRes."),
      confirm: { title: t("Mettre à jour {name} ?", { name: u.name }), body: t("winget télécharge et installe la version {v}. L'installeur peut demander les droits administrateur. Fermez le programme avant si il est ouvert.", { v: u.available }) },
      done: () => t("{name} mis à jour", { name: u.name }),
    });
  return { wg, check, upgrade, busy };
}
type Winget = ReturnType<typeof useWinget>;

/** Full list of one tile in a popup (instead of expanding the tile). */
function ListDialog({ title, sub, onClose, children }: { title: string; sub?: ReactNode; onClose: () => void; children: ReactNode }) {
  const t = useT();
  useEffect(() => {
    const k = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    addEventListener("keydown", k);
    return () => removeEventListener("keydown", k);
  }, [onClose]);
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal pg-modal" role="dialog" aria-modal="true" aria-label={title}>
        <div className="pg-mh">
          <div style={{ minWidth: 0 }}><h3>{title}</h3>{sub && <div className="sub">{sub}</div>}</div>
          <button className="btn ghost sm icon" aria-label={t("Fermer")} onClick={onClose}><X size={16} /></button>
        </div>
        <div className="pg-body pg-items" style={{ margin: "12px -8px 0" }}>{children}</div>
      </div>
    </div>
  );
}

/** Dashboard tiles: unused programs, extra toolchain versions, winget updates. */
function Watch({ data, unused, icons, reload, onUnused, onPick, winget }: {
  data: ProgramsList; unused: Program[]; icons: Record<string, ProgIcon>; reload: () => void; onUnused: () => void; onPick: (key: string) => void; winget: Winget;
}) {
  const t = useT();
  const cfg = useSettings().settings.programs;
  const { one, busy } = useUninstall();
  const { run, busy: rbusy } = useRunner();
  const { wg, check, upgrade, busy: wbusy } = winget;
  const [gone, setGone] = useState<string[]>([]);
  const [more, setMore] = useState<string | null>(null);
  const byKey = new Map(data.items.map((p) => [p.key, p]));
  // the unused tile has no gauge above its list: one more row fills the same height as its neighbours
  const N = 3;
  const NU = N + 1;
  const pick = (k: string) => { setMore(null); onPick(k); };
  const lim = <T,>(l: T[], n = N) => l.slice(0, n);
  const moreBtn = (k: string, n: number, max = N) => n > max
    ? <button className="btn ghost sm pg-w-more" onClick={() => setMore(k)}>{t("Voir les {n}", { n })}</button>
    : null;
  const sumOf = (l: { size: number }[]) => l.reduce((a, x) => a + x.size, 0);
  const uninstallBtn = (p: Program | undefined) => p && (
    <button className="btn sm danger" disabled={p.blocked || busy === p.key} onClick={() => one(p, reload)}>
      <BusyIcon on={busy === p.key} icon={<PackageX size={14} />} />{t("Désinstaller")}
    </button>
  );

  const top = [...unused].sort((a, b) => b.size - a.size);
  const topMax = top[0]?.size || 1;
  const extras = [
    ...data.toolchains.flatMap((g) => g.items.filter((i) => i.key !== g.keep).map((i) => ({ key: i.key, family: g.family, name: i.name, size: i.size, path: null as string | null }))),
    ...data.android.filter((a) => !gone.includes(a.path)).map((a) => ({ key: a.path, family: "Android SDK", name: a.name, size: a.size, path: a.path as string | null })),
  ].sort((a, b) => b.size - a.size);
  const kept = data.toolchains.reduce((a, g) => a + (g.items.find((i) => i.key === g.keep)?.size ?? 0), 0);
  const extraSize = sumOf(extras);
  const ORDER = ["major", "minor", "patch"];
  const updates = (wg?.data ?? []).map((u) => ({ ...u, kind: bump(u.version, u.available) })).sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind));
  const kinds = (["major", "minor", "patch"] as const).map((k) => [k, updates.filter((u) => u.kind === k).length] as const);
  const KIND_L = { major: t("majeures"), minor: t("mineures"), patch: t("correctifs") };
  const KIND_1 = { major: t("majeure"), minor: t("mineure"), patch: t("correctif") };
  const KIND_COLOR = { major: "var(--s2)", minor: "var(--s1)", patch: "var(--s3)" };

  const unusedRows = (l: Program[]) => l.map((p) => (
    <Item key={p.key} p={p} icon={icons[p.key]} name={p.name} value={bytes(p.size)} ratio={p.size / topMax} onOpen={() => pick(p.key)}
      sub={p.last_used ? t("il y a {t}", { t: duration(now() - p.last_used) }) : t("jamais vu")} action={uninstallBtn(p)} />
  ));
  const extraRows = (l: typeof extras) => l.map((x) => {
    const p = x.path ? undefined : byKey.get(x.key);
    return (
      <Item key={x.key} p={p} icon={icons[x.key]} name={x.name} sub={x.family} value={bytes(x.size)} onOpen={p ? () => pick(x.key) : undefined}
        action={x.path
          ? <button className="btn sm danger" disabled={rbusy === x.key} onClick={() => run(x.key, () => call("trash_path", { path: x.path }), {
              confirm: { title: t("Envoyer {name} à la Corbeille ?", { name: x.name }), body: t("Android Studio le retéléchargera si un projet en a besoin."), danger: true },
              done: () => { setGone([...gone, x.key]); call("log_cleanup", { kind: "android_sdk", label: x.name, gain: x.size }); },
            })}><BusyIcon on={rbusy === x.key} icon={<Trash2 size={14} />} />{t("Corbeille")}</button>
          : uninstallBtn(p)} />
    );
  });
  const updateRows = (l: typeof updates) => l.map((u) => {
    const p = byName(data.items, u.name);
    return (
      <Item key={u.id} wrap p={p} icon={p && icons[p.key]} name={u.name} onOpen={p ? () => pick(p.key) : undefined}
        sub={<><span className={`pg-ver ${u.kind}`}>{KIND_1[u.kind]}</span><span className="pg-vers" title={`${u.version} → ${u.available}`}>{u.version} → {u.available}</span></>}
        action={<button className="btn sm" disabled={wbusy === u.id} onClick={() => upgrade(u)}><BusyIcon on={wbusy === u.id} icon={<Download size={14} />} />{t("Mettre à jour")}</button>} />
    );
  });

  return (
    <div className="grid g3 mt">
      <Tile tone="t-unused" icon={<Clock size={16} />} title={t("Inutilisés depuis {d} j", { d: cfg.idle_days })}
        value={bytes(sumOf(top))} hint={t("{n} programmes", { n: top.length })}
        action={top.length > 0 && <button className="btn sm" onClick={onUnused}>{t("Voir tout")}</button>}
        more={moreBtn("unused", top.length, NU)}>
        {top.length === 0 && <div className="muted pg-w-empty">{t("Rien pour l'instant.")}</div>}
        {unusedRows(lim(top, NU))}
      </Tile>

      {cfg.toolchains && (
        <Tile tone="t-dup" icon={<Layers size={16} />} title={t("Versions en double")}
          value={bytes(extraSize)} hint={t("{n} en trop", { n: extras.length })}
          visual={extraSize + kept > 0 && (
            <>
              <Gauge parts={[[kept, "var(--s3)"], [extraSize, "oklch(0.6 0.15 290)"]]} />
              <div className="legend pg-legend"><span><i className="sw pg-keep" />{t("gardé")} <b>{bytes(kept)}</b></span><span><i className="sw pg-extra" />{t("en trop")} <b>{bytes(extraSize)}</b></span></div>
            </>
          )}
          more={moreBtn("tc", extras.length)}>
          {extras.length === 0 && <div className="muted pg-w-empty">{t("Une seule version de chaque toolchain.")}</div>}
          {extraRows(lim(extras))}
        </Tile>
      )}

      {cfg.winget && (
        <Tile tone="t-upd" icon={<Download size={16} />} title={t("Mises à jour")}
          value={wg ? updates.length : "—"} hint={wg ? t("vérifié il y a {t}", { t: duration(now() - wg.ts) }) : t("Pas encore vérifié")}
          action={<button className="btn sm" disabled={wbusy === "wg"} onClick={check}><BusyIcon on={wbusy === "wg"} icon={<RefreshCw size={13} />} />{t("Vérifier")}</button>}
          visual={updates.length > 0 && (
            <>
              <Gauge parts={kinds.map(([k, n]) => [n, KIND_COLOR[k]])} />
              <div className="legend pg-legend">{kinds.map(([k, n]) => <span key={k}><i className={`sw pg-${k}`} />{KIND_L[k]} <b>{n}</b></span>)}</div>
            </>
          )}
          more={moreBtn("wg", updates.length)}>
          {wg && updates.length === 0 && <div className="muted pg-w-empty">{t("Tout est à jour.")}</div>}
          {updateRows(lim(updates))}
        </Tile>
      )}

      {more === "unused" && <ListDialog title={t("Inutilisés depuis {d} j", { d: cfg.idle_days })} sub={t("{n} programmes · {s}", { n: top.length, s: bytes(sumOf(top)) })} onClose={() => setMore(null)}>{unusedRows(top)}</ListDialog>}
      {more === "tc" && <ListDialog title={t("Versions en double")} sub={t("{n} en trop", { n: extras.length })} onClose={() => setMore(null)}>{extraRows(extras)}</ListDialog>}
      {more === "wg" && <ListDialog title={t("Mises à jour")} sub={t("{n} mise(s) à jour disponible(s)", { n: updates.length })} onClose={() => setMore(null)}>{updateRows(updates)}</ListDialog>}
    </div>
  );
}

export default function Programs() {
  const t = useT();
  const nav = useNav();
  const { settings } = useSettings();
  const cfg = settings.programs;
  const { run, busy } = useRunner();
  const { many, one, busy: ubusy } = useUninstall();
  const winget = useWinget();
  const [data, setData] = useState<ProgramsList | null>(null);
  const [loading, setLoading] = useState(false);
  const [q, setQ] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [sort, setSort] = useState<[SortKey, 1 | -1]>(["size", -1]);
  const [sel, setSel] = useState<Set<string>>(new Set());
  const [detail, setDetail] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  const [measuring, setMeasuring] = useState(false);

  const load = (refresh: boolean) => {
    setLoading(true);
    return call<ProgramsList | null>("programs_list", { refresh }).then((d) => { if (d) setData(d); }).finally(() => setLoading(false));
  };
  // the last list shows at once, a fresh one follows
  useEffect(() => { if (settings.modules.programs) load(false).then(() => load(true)); }, [settings.modules.programs]);
  const [icons, setIcons] = useState<Record<string, ProgIcon>>({});
  const hasData = !!data;
  useEffect(() => { if (hasData) call<Record<string, ProgIcon>>("program_icons").then(setIcons).catch(() => {}); }, [hasData]);
  const reload = () => { setSel(new Set()); load(true); };
  useEvent<ProgramsList>("programs-updated", setData);
  useEvent<boolean>("programs-measuring", setMeasuring);
  useWork(loading, t("Lecture des programmes installés…"), "programs-load");
  useWork(measuring, t("Mesure de la taille des programmes…"), "programs-measure");

  const idle = cfg.idle_days * DAY;
  const unused = (p: Program) => (p.last_used ? now() - p.last_used >= idle : !!data?.since && now() - data.since >= idle);
  const visible = useMemo(() => (data?.items ?? []).filter((p) => cfg.show_system || !p.hidden), [data, cfg.show_system]);
  const list = useMemo(() => {
    const s = q.trim().toLowerCase();
    const l = visible.filter((p) =>
      (!s || p.name.toLowerCase().includes(s) || p.publisher.toLowerCase().includes(s))
      && (filter === "all" || (filter === "unused" && unused(p) && !p.runtime) || (filter === "runtimes" && !!p.runtime) || (filter === "store" && p.source === "store")));
    const [k, dir] = sort;
    const val = (p: Program) => (k === "name" ? p.name.toLowerCase() : (p[k] ?? 0));
    return l.sort((a, b) => (val(a) < val(b) ? -dir : val(a) > val(b) ? dir : 0));
  }, [visible, q, filter, sort, idle]);

  if (!settings.modules.programs) {
    return (
      <div className="page">
        <div className="page-head"><div><h1>{t("Programmes")}</h1></div></div>
        <Card><Empty icon={<AppWindow size={24} />} title={t("Module désactivé")}>
          <button className="btn mt" onClick={() => { location.hash = "modules"; nav("settings"); }}>{t("Activer dans les Paramètres")}</button>
        </Empty></Card>
      </div>
    );
  }

  const sum = (l: Program[]) => l.reduce((a, p) => a + p.size, 0);
  const unusedList = visible.filter((p) => unused(p) && !p.runtime);
  const recent = visible.filter((p) => p.installed && now() - p.installed < 30 * DAY);
  const dupExtra = (data?.toolchains ?? []).reduce((a, g) => a + g.extra, 0);
  const chosen = visible.filter((p) => sel.has(p.key));
  const measure = (keys?: string[]) => run("measure", () => call<ProgramsList>("programs_measure", { keys: keys ?? null }), { label: t("Mesure de la taille des programmes…"), kind: "programs-measure", done: (d) => { setData(d); return t("Tailles mesurées"); } });
  const maxSize = Math.max(1, ...list.map((p) => p.size));
  const tree: TreeNode = {
    name: t("Programmes"), path: null, size: sum(list),
    children: [...list].sort((a, b) => b.size - a.size).filter((p) => p.size > 0).slice(0, 250).map((p) => ({
      name: p.name, path: p.key, size: p.size, color: tint(p, icons[p.key]), icon: icons[p.key]?.src,
      sub: p.last_used ? t("utilisé il y a {t}", { t: duration(now() - p.last_used) }) : t("jamais vu"),
    })),
  };
  const head = (k: SortKey, label: string, right = false) => (
    <button className={`${sort[0] === k ? "on" : ""} ${right ? "r" : ""}`} onClick={() => setSort([k, sort[0] === k ? (-sort[1] as 1 | -1) : k === "name" ? 1 : -1])}>
      {label}{sort[0] === k && (sort[1] === 1 ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
    </button>
  );
  const shown = all ? list : list.slice(0, 80);
  const focus = (key: string) => setDetail(key);
  const dp = detail ? data?.items.find((x) => x.key === detail) : undefined;
  const sources = [t("historique DevRes depuis le {d}", { d: date(data?.since) }), data?.userassist && t("menu Démarrer et Explorateur"), cfg.prefetch && data?.prefetch_ts && t("Prefetch du {d}", { d: date(data.prefetch_ts) })].filter(Boolean).join(" · ");

  return (
    <div className="page">
      <div className="page-head">
        <div>
          <h1>{t("Programmes")}</h1>
          <p>{t("Tout ce qui est installé sur Windows : taille, ancienneté, dernière utilisation et ce qui en dépend. Cliquez un programme pour son détail.")}</p>
        </div>
        <div className="actions">
          <button className="btn primary" disabled={busy === "measure"} onClick={() => measure()} title={t("Mesure la taille réelle de chaque dossier d'installation (peut prendre une minute)")}>
            <BusyIcon on={busy === "measure"} icon={<Ruler size={15} />} />{t("Mesurer les tailles")}
          </button>
          <button className="btn ghost icon" disabled={loading} title={t("Rafraîchir")} onClick={reload}>{loading ? <Loader2 size={15} className="spin" /> : <RefreshCw size={15} />}</button>
        </div>
      </div>

      <div className="grid g4">
        <Stat label={t("Taille totale")} icon={<AppWindow size={15} />} value={data ? sum(visible) : undefined} hint={t("{n} programmes", { n: visible.length })} />
        <Stat label={t("Toolchains en double")} icon={<Layers size={15} />} value={data ? dupExtra : undefined} hint={t("{n} familles", { n: data?.toolchains.length ?? 0 })} />
        <Stat label={t("Installés ces 30 jours")} icon={<Sparkles size={15} />} value={data ? sum(recent) : undefined} hint={t("{n} programmes", { n: recent.length })} />
        <Stat hero label={t("Inutilisés depuis {d} j", { d: cfg.idle_days })} icon={<Clock size={15} />} value={data ? sum(unusedList) : undefined} hint={t("{n} programmes", { n: unusedList.length })}
          onClick={() => { setFilter("unused"); setTimeout(() => document.getElementById("pg-list")?.scrollIntoView({ behavior: "smooth", block: "start" }), 50); }} />
      </div>

      {!data && <div className="skeleton mt" style={{ height: 300 }} />}
      {data && (
        <>
          <Watch data={data} unused={unusedList} icons={icons} reload={reload} onPick={focus} winget={winget}
            onUnused={() => { setFilter("unused"); setTimeout(() => document.getElementById("pg-list")?.scrollIntoView({ behavior: "smooth", block: "start" }), 50); }} />

          <Card className="mt" title={t("Répartition de la taille")} sub={t("Cliquez un programme pour ouvrir son détail")} icon={<Layers size={16} />}>
            {tree.children!.length > 0 ? <TreemapView root={tree} height={480} onLeaf={(n) => n.path && focus(n.path)} /> : <Empty icon={<Ruler size={22} />} title={t("Tailles inconnues")} />}
          </Card>

          <Card className="mt" title={t("Tous les programmes")} icon={<AppWindow size={16} />}
            sub={<span className="row" style={{ gap: 6 }}>{t("Dernière utilisation d'après : {s}", { s: sources })}
              <span title={t("Un programme lancé autrement (service, ligne de commande) peut apparaître comme inutilisé.")}><Info size={13} /></span>
              {cfg.prefetch && <button className="btn ghost sm" disabled={busy === "pf"} onClick={() => run("pf", () => call<ProgramsList>("programs_prefetch"), { label: t("Lecture du Prefetch…"), kind: "prefetch", done: (d) => { setData(d); return t("Prefetch lu"); } })}>
                <BusyIcon on={busy === "pf"} icon={<ShieldAlert size={13} />} />{t("Lire le Prefetch (admin)")}</button>}</span>}>
            <div className="pg-toolbar" id="pg-list">
              <div className="search"><Search size={14} /><input className="input" placeholder={t("Nom ou éditeur")} value={q} onChange={(e) => setQ(e.target.value)} /></div>
              <Seg value={filter} onChange={setFilter} options={[["all", t("Tous")], ["unused", t("Inutilisés")], ["runtimes", t("Composants partagés")], ["store", "Store"]]} />
              <span className="muted" style={{ marginLeft: "auto", fontSize: 12.5 }}>{t("{n} programmes · {s}", { n: list.length, s: bytes(sum(list)) })}</span>
            </div>
            <div className="pg-head">
              <input type="checkbox" aria-label={t("Tout sélectionner")} checked={chosen.length > 0 && list.filter((p) => !p.blocked).every((p) => sel.has(p.key))}
                onChange={(e) => setSel(new Set(e.target.checked ? list.filter((p) => !p.blocked).map((p) => p.key) : []))} />
              {head("name", t("Nom"))}{head("size", t("Taille"), true)}{head("installed", t("Installé"))}{head("last_used", t("Dernière utilisation"))}<span />
            </div>
            {list.length === 0 && <Empty icon={<Search size={22} />} title={t("Aucun programme")} />}
            {shown.map((p) => (
              <Row key={p.key} p={p} since={data.since} icon={icons[p.key]} ratio={p.size / maxSize} checked={sel.has(p.key)} onOpen={() => setDetail(p.key)} reload={reload}
                onCheck={(v) => setSel((s) => { const n = new Set(s); if (v) n.add(p.key); else n.delete(p.key); return n; })} />
            ))}
            {list.length > shown.length && <button className="btn ghost sm cl-more" onClick={() => setAll(true)}><ChevronRight size={14} />{t("Afficher les {n} autres", { n: list.length - shown.length })}</button>}
          </Card>

          {dp && (
            <ProgramDialog p={dp} icon={icons[dp.key]} since={data.since} busy={ubusy === dp.key} measuring={busy === "measure"} update={winget.wg?.data.find((u) => byName(data.items, u.name)?.key === dp.key)} updating={winget.busy !== null && winget.busy === winget.wg?.data.find((u) => byName(data.items, u.name)?.key === dp.key)?.id} onUpdate={() => { const u = winget.wg?.data.find((x) => byName(data.items, x.name)?.key === dp.key); if (u) winget.upgrade(u); }} onClose={() => setDetail(null)}
              onMeasure={() => measure([dp.key])} onUninstall={() => { setDetail(null); one(dp, reload); }} />
          )}

          {chosen.length > 0 && (
            <div className="pg-batch">
              <b>{t("{n} sélectionnés", { n: chosen.length })}</b><span className="muted">{bytes(sum(chosen))}</span>
              {chosen.some((p) => RANK[p.risk] >= RANK.danger) && <span className="badge bad"><AlertTriangle size={11} />{t("contient des programmes risqués")}</span>}
              <span style={{ marginLeft: "auto" }} />
              <button className="btn ghost sm" onClick={() => setSel(new Set())}>{t("Annuler la sélection")}</button>
              <button className="btn danger solid sm" disabled={ubusy === "batch"} onClick={() => many(chosen, reload)}>
                <BusyIcon on={ubusy === "batch"} icon={<PackageX size={14} />} />{t("Désinstaller {n}", { n: chosen.length })}
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
