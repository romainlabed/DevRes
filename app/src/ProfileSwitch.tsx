// Preview of a profile change (from the page, the tray or a shortcut), then its report.
import { useEffect, useState } from "react";
import { Check, CircleSlash, Loader2, Play, Settings2, UserRound, TriangleAlert, XCircle } from "lucide-react";
import { bytes, call, ProfileStep, StepResult, useEvent } from "./api";
import { useNav, useSettings } from "./App";
import { styled } from "./accent";
import { useT } from "./i18n";
import { AppLogo, useApps } from "./applist";
import { ProfileIcon } from "./pages/Profiles";
import { PillMenu, useUi } from "./ui";

const EVT = "devres-profile";
/** Opens the preview for a profile ("" = leave the current one). */
export const askProfile = (id: string) => dispatchEvent(new CustomEvent(EVT, { detail: id }));

const KIND: Record<string, string> = {
  quit: "Fermer {name}", launch: "Lancer {name}", container_stop: "Arrêter le conteneur {name}", container_pause: "Mettre en pause le conteneur {name}",
  container_start: "Démarrer le conteneur {name}", docker_desktop: "Fermer {name}", distro: "Arrêter la distribution {name}", wsl: "Arrêter WSL ({name})",
  cache: "Vider le cache WSL", command: "Commande : {name}", restore: "Relancer {name}",
};
export const WHY: Record<string, string> = {
  in_use: "un terminal, VS Code ou Claude Code y est ouvert", recent: "utilisé il y a peu", running: "déjà lancé", not_running: "pas lancé",
  still_running: "toujours actif : l'app demande peut-être d'enregistrer, ou reste près de l'horloge", no_window: "pas de fenêtre à fermer : fermez-la depuis son icône près de l'horloge",
};

/** Title bar: the active profile, and a menu to change it (through the same preview). */
export function ProfileMenu() {
  const t = useT();
  const go = useNav();
  const { settings: { profiles }, profile } = useSettings();
  const value = profile?.id ?? "";
  return (
    <div className={`prof-menu ${value ? "on" : ""}`} style={{ WebkitAppRegion: "no-drag" } as any}>
      <PillMenu label={t("Profil")} value={value}
        onChange={(v) => { if (v === "manage") go("profiles"); else if (v || value) askProfile(v); }}
        options={[
          { value: "", label: t("Aucun profil"), icon: <UserRound size={14} /> },
          ...profiles.map((p) => ({ value: p.id, label: p.name, icon: <span {...styled(p.style, "prof-ic")}><ProfileIcon icon={p.icon} size={14} /></span> })),
          { value: "manage", label: profiles.length ? t("Gérer les profils") : t("Créer un profil"), icon: <Settings2 size={14} />, group: t("Profils") },
        ]} />
    </div>
  );
}

export function ProfileSwitch() {
  const t = useT();
  const { toast } = useUi();
  const { settings } = useSettings();
  const { info, apps } = useApps();
  const [id, setId] = useState<string | null>(null);
  const [steps, setSteps] = useState<ProfileStep[] | null>(null);
  const [on, setOn] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<{ results: StepResult[]; freed: number } | null>(null);

  const open = (id: string) => {
    if (busy) return;
    setId(id); setSteps(null); setReport(null);
    call<ProfileStep[]>("profile_plan", { id }).then((s) => { setSteps(s); setOn(new Set(s.filter((x) => x.state === "do").map((x) => x.key))); }, (e) => { setId(null); toast(false, String(e)); });
  };
  const pending = () => { call<string | null>("profile_pending").then((p) => p != null && open(p)); };
  useEffect(() => { pending(); }, []); // the window may have been opened by the tray for this
  useEvent("profile-ask", pending);
  useEffect(() => {
    const f = (e: Event) => open((e as CustomEvent<string>).detail);
    addEventListener(EVT, f);
    return () => removeEventListener(EVT, f);
  });

  if (id == null) return null;
  const name = settings.profiles.find((p) => p.id === id)?.name;
  const isApp = (s: { kind: string }) => s.kind === "quit" || s.kind === "launch" || s.kind === "restore";
  const app = (s: { kind: string; name: string }) => (isApp(s) ? info(s.name) ?? apps?.installed.find((a) => a.name === s.name) : undefined);
  const label = (s: { kind: string; name: string }) => t(KIND[s.kind] ?? s.kind, { name: app(s)?.name ?? s.name });
  const logo = (s: { kind: string; name: string }) => isApp(s) && <AppLogo small name={app(s)?.name ?? s.name} icon={app(s)?.icon} />;
  const close = () => !busy && setId(null);
  const run = async () => {
    setBusy(true);
    try { setReport(await call("profile_run", { id, keys: [...on] })); } catch (e) { toast(false, String(e)); setId(null); } finally { setBusy(false); }
  };
  const toggle = (k: string) => setOn((s) => { const n = new Set(s); if (!n.delete(k)) n.add(k); return n; });
  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && close()} onKeyDown={(e) => e.key === "Escape" && close()}>
      <div className="modal" role="dialog" aria-modal="true" style={{ width: "min(600px, calc(100vw - 40px))" }}>
        <h3>{report ? (id ? t("Profil {name} activé", { name: name ?? "" }) : t("Profil quitté")) : id ? t("Activer le profil {name} ?", { name: name ?? "" }) : t("Quitter le profil ?")}</h3>
        {report ? (
          <>
            {report.freed > 50 << 20 && <div className="modal-body">{t("RAM libérée : {n}", { n: bytes(report.freed) })}</div>}
            <div className="list steps">
              {!report.results.length && <div className="muted">{t("Rien à faire de plus.")}</div>}
              {report.results.map((r, i) => (
                <div className="li" key={i}>
                  {r.ok ? <Check size={16} color="var(--good)" /> : <XCircle size={16} color="var(--bad)" />}
                  {logo(r)}<span className="grow">{label(r)}{r.error && <small className="muted">{t(WHY[r.error] ?? r.error)}</small>}</span>
                </div>
              ))}
            </div>
          </>
        ) : !steps ? <div className="skeleton" style={{ height: 120 }} /> : (
          <>
            <div className="modal-body">{steps.some((s) => s.state !== "skip") ? t("Décochez ce que vous voulez garder tel quel.") : t("Rien à arrêter ni à lancer pour l'instant.")}</div>
            <div className="list steps">
              {steps.map((s) => (
                <label className="li" key={s.key} style={s.state === "skip" ? { opacity: 0.55 } : undefined}>
                  {s.state === "skip" ? <CircleSlash size={16} /> : <input type="checkbox" checked={on.has(s.key)} disabled={busy} onChange={() => toggle(s.key)} />}
                  {logo(s)}<span className="grow">{label(s)}{s.why && <small className="muted">{t(WHY[s.why])}</small>}</span>
                  {s.state === "ask" && <span className="badge warn"><TriangleAlert size={12} />{t("À vous de décider")}</span>}
                </label>
              ))}
            </div>
          </>
        )}
        <div className="foot">
          {report ? <button autoFocus className="btn primary" onClick={close}>{t("Fermer")}</button> : (<>
            <button className="btn ghost" disabled={busy} onClick={close}>{t("Annuler")}</button>
            <button autoFocus className="btn primary" disabled={busy || !steps} onClick={run}>{busy ? <Loader2 size={15} className="spin" /> : <Play size={15} />}{id ? t("Activer") : t("Quitter le profil")}</button>
          </>)}
        </div>
      </div>
    </div>
  );
}
