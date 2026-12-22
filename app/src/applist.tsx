// Apps chosen by logo: the picker (what runs now, what is installed) and the editable list built on it.
import { ReactNode, useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { AppWindow, Check, Plus, Search, X } from "lucide-react";
import { bytes, call, percent } from "./api";
import { useSnap } from "./App";
import { useT } from "./i18n";
import { ProgIcon, tint } from "./pages/Programs";
import { Empty, Seg } from "./ui";

export type RunningApp = { process: string; name: string; window: boolean; protected: boolean; icon: ProgIcon | null };
export type InstalledApp = { name: string; process: string | null; path: string; system: boolean; icon: ProgIcon | null };
type Apps = { running: RunningApp[]; installed: InstalledApp[] };

// Windows processes whose own name says nothing
const SYSTEM: Record<string, string> = {
  system: "Noyau de Windows", "system interrupts": "Interruptions matérielles", msmpeng: "Antivirus Defender", dwm: "Affichage des fenêtres",
  svchost: "Services Windows", audiodg: "Moteur audio Windows", wmiprvse: "Mesures système (WMI)", "memory compression": "Compression de la RAM",
};

const clean = (s: string) => s.trim().toLowerCase().replace(/\.exe$/, "");

let cache: Apps | null = null, read = 0;
const subs = new Set<(a: Apps) => void>();
const load = () => {
  if (Date.now() - read < 5000) return;
  read = Date.now();
  call<Apps>("apps_list").then((a) => { cache = a; subs.forEach((f) => f(a)); }, () => {});
};

/** Names and logos of the apps; `info` finds one by process name. Read again when a page or the picker opens. */
export function useApps() {
  const t = useT();
  const [apps, setApps] = useState(cache);
  useEffect(() => { subs.add(setApps); load(); return () => { subs.delete(setApps); }; }, []);
  return useMemo(() => {
    const m = new Map<string, { name: string; icon: ProgIcon | null }>();
    apps?.installed.forEach((a) => a.process && !m.has(a.process) && m.set(a.process, a));
    apps?.running.forEach((a) => m.set(a.process, a));
    for (const [k, v] of Object.entries(SYSTEM)) m.set(k, { name: t(v), icon: m.get(k)?.icon ?? null });
    return { apps, info: (process: string) => m.get(clean(process)) };
  }, [apps, t]);
}

export function AppLogo({ name, icon, small }: { name: string; icon?: ProgIcon | null; small?: boolean }) {
  return (
    <span className={`pg-logo ${small ? "sm" : ""}`} style={{ ["--c" as string]: tint({ name }, icon ?? undefined) }}>
      {icon ? <img src={icon.src} alt="" draggable={false} /> : <b>{name.trim().charAt(0).toUpperCase()}</b>}
    </span>
  );
}

type Tile = { id: string; name: string; sub: string; icon: ProgIcon | null; group: "open" | "bg" | "inst"; system?: boolean; app: { name: string; process: string; path: string } };

/** `launch`: apps to start (whole Start menu). Otherwise apps by process: those running first, then the installed ones. */
export function AppPicker({ title, launch, isOn, onToggle, onClose }: { title: string; launch?: boolean; isOn: (a: Tile["app"]) => boolean; onToggle: (a: Tile["app"]) => void; onClose: () => void }) {
  const t = useT();
  const { apps } = useApps();
  const groups = useSnap()?.windows?.groups;
  const [q, setQ] = useState("");
  const [tab, setTab] = useState<Tile["group"]>(launch ? "inst" : "open");
  useEffect(() => {
    load();
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); onClose(); } };
    document.addEventListener("keydown", key, true);
    return () => document.removeEventListener("keydown", key, true);
  }, []);

  const use = new Map((groups ?? []).map((g) => [clean(g.name), g]));
  // heaviest first, in the order found when the list was read: tiles must not move under the mouse
  const tiles = useMemo((): Tile[] => {
    if (!apps) return [];
    const running = launch ? [] : apps.running.filter((a) => !a.protected).sort((a, b) => (use.get(b.process)?.mem ?? 0) - (use.get(a.process)?.mem ?? 0)).map((a): Tile =>
      ({ id: `r:${a.process}`, name: a.name, sub: a.process, icon: a.icon, group: a.window ? "open" : "bg", app: { name: a.name, process: a.process, path: "" } }));
    const seen = new Set(running.map((r) => r.app.process));
    const inst = apps.installed.filter((a) => launch || (a.process && !seen.has(a.process))).map((a): Tile =>
      ({ id: a.path, name: a.name, sub: a.process ?? "", icon: a.icon, group: "inst", system: a.system, app: { name: a.name, process: a.process ?? "", path: a.path } }));
    return [...running, ...inst.filter((a) => !a.system), ...inst.filter((a) => a.system)];
  }, [apps, launch]);
  const f = q.trim().toLowerCase();
  const shown = tiles.filter((x) => (f ? x.name.toLowerCase().includes(f) || x.sub.includes(clean(f)) : x.group === tab));
  const n = (g: Tile["group"]) => tiles.filter((x) => x.group === g).length;

  return createPortal(
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal picker" role="dialog" aria-modal="true" aria-label={title}>
        <h3>{title}</h3>
        <div className="row wrap" style={{ gap: 10, margin: "8px 0 12px" }}>
          <div className="search grow"><Search size={14} /><input className="input" autoFocus style={{ width: "100%" }} placeholder={t("Rechercher une app")} aria-label={t("Rechercher une app")} value={q} onChange={(e) => setQ(e.target.value)} /></div>
          {!launch && <Seg value={f ? ("" as Tile["group"]) : tab} onChange={(v) => { setQ(""); setTab(v); }} options={[["open", `${t("Ouvertes")} ${n("open")}`], ["bg", `${t("En arrière-plan")} ${n("bg")}`], ["inst", `${t("Installées")} ${n("inst")}`]]} />}
        </div>
        <div className="picker-grid">
          {!apps && [...Array(9)].map((_, i) => <div key={i} className="skeleton" style={{ height: 60 }} />)}
          {shown.map((x) => {
            const g = use.get(x.app.process), on = isOn(x.app);
            return (
              <button key={x.id} type="button" className={`app-tile ${on ? "on" : ""}`} aria-pressed={on} onClick={() => onToggle(x.app)}>
                <AppLogo name={x.name} icon={x.icon} />
                <span className="grow"><b>{x.name}</b><small>{g && !launch ? `${percent(g.cpu)} · ${bytes(g.mem)}` : x.sub || t("Menu Démarrer")}</small></span>
                {on && <span className="tick"><Check size={12} /></span>}
              </button>
            );
          })}
        </div>
        {apps && !shown.length && <Empty icon={<Search size={24} />} title={t("Aucune app ne correspond")} />}
        <div className="foot"><button className="btn primary" onClick={onClose}>{t("Terminé")}</button></div>
      </div>
    </div>, document.body);
}

/** Apps by process name, as logos, with the picker to add or remove some. */
export function AppList({ names, onChange, title, children }: { names: string[]; onChange: (v: string[]) => void; title: string; children?: ReactNode }) {
  const t = useT();
  const { info } = useApps();
  const [open, setOpen] = useState(false);
  const toggle = (n: string) => onChange(names.includes(n) ? names.filter((x) => x !== n) : [...names, n]);
  return (
    <div className="applist">
      {names.map((n) => {
        const a = info(n);
        return (
          <span key={n} className="app-pill" title={n}><AppLogo small name={a?.name ?? n} icon={a?.icon} />{a?.name ?? n}
            <button type="button" aria-label={`${t("Retirer")} ${a?.name ?? n}`} title={t("Retirer")} onClick={() => toggle(n)}><X size={13} /></button>
          </span>
        );
      })}
      <button type="button" className="btn sm" onClick={() => setOpen(true)}>{names.length ? <Plus size={14} /> : <AppWindow size={14} />}{names.length ? t("Ajouter") : t("Choisir des apps")}</button>
      {children}
      {open && <AppPicker title={title} isOn={(a) => names.includes(a.process)} onToggle={(a) => toggle(a.process)} onClose={() => setOpen(false)} />}
    </div>
  );
}
