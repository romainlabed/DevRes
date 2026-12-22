import { KeyboardEvent, ReactNode, useEffect, useState } from "react";
import { AppWindow, BookOpen, Briefcase, ChevronRight, CodeXml, Coffee, Container, Film, Gamepad2, Keyboard, Link, LogOut, Moon, Music, Palette, Pencil, Play, Plus, Rocket, Save, ShieldCheck, SlidersHorizontal, Terminal, Trash2, Turtle, X } from "lucide-react";
import { call, Profile, ProfilesState, useEvent } from "../api";
import { useSettings, useSnap } from "../App";
import { look, styled } from "../accent";
import { StyleChoice, styleName } from "../stylechoice";
import { useT } from "../i18n";
import { AppList, AppLogo, AppPicker, useApps } from "../applist";
import { askProfile } from "../ProfileSwitch";
import { Card, PillMenu, RangeField, Seg, Setting, Switch, useUi } from "../ui";

const ICONS: Record<string, typeof Play> = { game: Gamepad2, work: Briefcase, code: CodeXml, chill: Coffee, music: Music, film: Film, art: Palette, study: BookOpen, night: Moon, rocket: Rocket };
export const ProfileIcon = ({ icon, size = 20 }: { icon: string; size?: number }) => { const I = ICONS[icon] ?? Rocket; return <I size={size} />; };

/** Style a new profile starts with, by icon. */
const STYLE: Record<string, string> = { game: "Néon", work: "Océan", code: "Cyber", chill: "Aurore", music: "Rose", film: "Rubis", art: "Feu et glace", study: "Forêt", night: "Graphite", rocket: "Lave" };
const styleFor = (icon: string) => look(STYLE[icon] ?? STYLE.rocket);

const blank = (p: Partial<Profile> = {}): Profile => ({
  id: "", name: "", icon: "rocket", style: styleFor(p.icon ?? "rocket"), quit: [], launch: [], containers: [], docker: "keep", wsl: "keep", distros: [], idle_minutes: 30, drop_caches: false,
  protect: [], slow: [], commands: [], shortcut: "", no_confirm: false, ...p,
});

// draft written by the assistant, opened in the editor
let draft: Profile | null = null;
const DRAFT = "devres-profile-draft";
export const openDraft = (p: Profile) => { draft = p; dispatchEvent(new Event(DRAFT)); };
const takeDraft = () => { const d = draft; draft = null; return d; };

/** "Ctrl+Alt+KeyJ" → "Ctrl + Alt + J" */
const showKeys = (s: string) => s.split("+").map((k) => k.replace(/^(Key|Digit)/, "")).join(" + ");

function Shortcut({ value, onChange }: { value: string; onChange: (v: string) => void }) {
  const t = useT();
  const press = (e: KeyboardEvent) => {
    if (e.key === "Tab") return;
    e.preventDefault();
    // letters follow the keyboard layout (AZERTY), the rest is the physical key
    const key = /^[a-z]$/i.test(e.key) ? `Key${e.key.toUpperCase()}` : /^(Digit\d|F\d{1,2})$/.test(e.code) ? e.code : null;
    const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean);
    if (key && (mods.some((m) => m !== "Shift") || key.startsWith("F"))) onChange([...mods, key].join("+"));
  };
  return (
    <div className="row">
      <input className="input" readOnly style={{ width: 190 }} value={value ? showKeys(value) : ""} placeholder={t("Cliquez puis tapez")} aria-label={t("Raccourci clavier")} onKeyDown={press} />
      {value && <button className="btn sm icon ghost" title={t("Retirer")} onClick={() => onChange("")}><X size={14} /></button>}
    </div>
  );
}

function Editor({ start, onDone }: { start: Profile; onDone: () => void }) {
  const t = useT();
  const snap = useSnap();
  const { settings, update } = useSettings();
  const { toast } = useUi();
  const { info, apps } = useApps();
  const [p, setP] = useState(start);
  const [picking, setPicking] = useState(false);
  const [styles, setStyles] = useState(false);
  const [more, setMore] = useState(start.commands.length > 0 || start.no_confirm);
  const set = (x: Partial<Profile>) => setP({ ...p, ...x });
  // an app has one role: close it, or put it first, or slow it down
  const role = (k: "quit" | "protect" | "slow", v: string[]) => {
    const others = Object.fromEntries((["quit", "protect", "slow"] as const).filter((o) => o !== k).map((o) => [o, p[o].filter((n) => !v.includes(n))]));
    set({ ...others, [k]: v });
  };
  const at = <T,>(l: T[], i: number, x: Partial<T>) => l.map((v, j) => (j === i ? { ...v, ...x } : v));
  const cut = <T,>(l: T[], i: number) => l.filter((_, j) => j !== i);
  const containers = (snap?.docker?.engines ?? []).flatMap((e) => e.containers ?? []);
  const known = [
    ...[...new Set(containers.map((c) => c.project).filter((x): x is string => !!x))].map((name) => ({ name, project: true })),
    ...containers.map((c) => ({ name: c.name, project: false })),
  ].filter((c) => !p.containers.some((r) => r.name === c.name && r.project === c.project));
  const distros = (snap?.wsl.distros ?? []).map((d) => d.name).filter((n) => n !== "docker-desktop");

  const save = async () => {
    const name = p.name.trim();
    if (!name) return toast(false, t("Donnez un nom au profil."));
    const done = { ...p, name, id: p.id || crypto.randomUUID(), launch: p.launch.filter((l) => l.path.trim()), commands: p.commands.filter((c) => c.line.trim()).map((c) => ({ ...c, name: c.name.trim() || c.line.trim().slice(0, 40) })) };
    const profiles = p.id ? settings.profiles.map((x) => (x.id === p.id ? done : x)) : [...settings.profiles, done];
    try { await update({ profiles }); onDone(); } catch (e) { toast(false, String(e)); }
  };

  return (
    <div className="stack">
      <Card>
        <div className="prof-id">
          <span {...styled(p.style, "prof-icon")}><ProfileIcon icon={p.icon} size={26} /></span>
          <div className="grow">
            <input className="input prof-name" autoFocus maxLength={40} placeholder={t("Nom du profil")} value={p.name} onChange={(e) => set({ name: e.target.value })} aria-label={t("Nom du profil")} />
            <div className="row wrap" style={{ gap: 4, marginTop: 8 }} role="radiogroup" aria-label={t("Icône")}>
              {Object.keys(ICONS).map((k) => <button key={k} type="button" role="radio" aria-checked={p.icon === k} aria-label={k} className={`icon-pick ${p.icon === k ? "on" : ""}`} onClick={() => set({ icon: k, ...(p.style && styleName(p.style) === STYLE[p.icon] ? { style: styleFor(k) } : {}) })}><ProfileIcon icon={k} size={16} /></button>)}
            </div>
          </div>
          <div><small className="muted" style={{ display: "block", marginBottom: 6 }}>{t("Raccourci clavier")}</small><Shortcut value={p.shortcut} onChange={(shortcut) => set({ shortcut })} /></div>
        </div>
      </Card>

      <Card title={t("Style")} sub={t("L'app prend ces couleurs tant que le profil est actif : vous voyez d'un coup d'œil lequel tourne.")} icon={<Palette size={16} />}
        right={<div className="row" style={{ gap: 8 }}>
          {p.style && <button type="button" className="btn sm" aria-expanded={styles} onClick={() => setStyles(!styles)}><span {...styled(p.style, "prof-swatch")} />{t(styleName(p.style) ?? "Personnalisé")}<ChevronRight size={14} style={{ transform: styles ? "rotate(90deg)" : undefined }} /></button>}
          <Seg value={p.style ? "own" : "app"} onChange={(v) => { set({ style: v === "app" ? null : p.style ?? styleFor(p.icon) }); setStyles(v === "own"); }} options={[["app", t("Celui de l'app")], ["own", t("Le sien")]]} />
        </div>}>
        {p.style && styles && <StyleChoice value={p.style} onPick={(style) => set({ style })} />}
      </Card>

      <Card title={t("Apps")} sub={t("Choisissez ce qui arrive à chacune quand le profil s'active.")} icon={<AppWindow size={16} />}>
        <div className="grid g2">
          <div className="lane">
            <div className="lane-head"><span className="icon-chip"><Rocket size={16} /></span><div><b>{t("Lancer")}</b><small>{t("Démarrées si elles ne tournent pas déjà.")}</small></div></div>
            {p.launch.map((l, i) => {
              const own = apps?.installed.find((a) => a.path === l.path);
              const name = l.name || info(l.process)?.name || l.path;
              return (
                <div className="prof-launch" key={i}>
                  {l.name ? <><AppLogo small name={name} icon={own?.icon ?? info(l.process)?.icon} /><b className="grow ellipsis">{name}</b></>
                    : <input className="input mono grow" autoFocus={!l.path} placeholder={t("C:\\…\\app.exe ou steam://…")} aria-label={t("Chemin ou lien")} value={l.path} onChange={(e) => set({ launch: at(p.launch, i, { path: e.target.value }) })} />}
                  {(!l.name || l.process) && <button type="button" className={`chip ${l.close ? "on" : ""}`} aria-pressed={l.close} title={t("La fermer aussi quand on quitte le profil")} onClick={() => set({ launch: at(p.launch, i, { close: !l.close }) })}>{t("Fermer en quittant")}</button>}
                  <button className="btn sm icon ghost" title={t("Retirer")} aria-label={`${t("Retirer")} ${name}`} onClick={() => set({ launch: cut(p.launch, i) })}><X size={14} /></button>
                </div>
              );
            })}
            <div className="row wrap" style={{ gap: 8 }}>
              <button type="button" className="btn sm" onClick={() => setPicking(true)}><Plus size={14} />{t("Choisir des apps")}</button>
              <button type="button" className="btn sm ghost" onClick={() => set({ launch: [...p.launch, { path: "", name: "", process: "", args: "", close: false }] })}><Link size={14} />{t("Chemin ou lien")}</button>
            </div>
          </div>
          <div className="lane">
            <div className="lane-head"><span className="icon-chip"><X size={16} /></span><div><b>{t("Fermer")}</b><small>{t("Comme un clic sur leur croix : elles peuvent demander d'enregistrer. Jamais de force.")}</small></div></div>
            <AppList title={t("Apps à fermer")} names={p.quit} onChange={(v) => role("quit", v)} />
          </div>
          <div className="lane">
            <div className="lane-head"><span className="icon-chip"><ShieldCheck size={16} /></span><div><b>{t("Toujours en premier")}</b><small>{t("Passent avant les autres quand le processeur manque.")}</small></div></div>
            <AppList title={t("Toujours en premier")} names={p.protect} onChange={(v) => role("protect", v)} />
          </div>
          <div className="lane">
            <div className="lane-head"><span className="icon-chip"><Turtle size={16} /></span><div><b>{t("Freinées quand le processeur sature")}</b><small>{t("En plus de celles de la page Processeur, tant que le profil est actif.")}</small></div></div>
            <AppList title={t("Freinées quand le processeur sature")} names={p.slow} onChange={(v) => role("slow", v)} />
          </div>
        </div>
      </Card>
      {picking && <AppPicker launch title={t("Apps à lancer")} onClose={() => setPicking(false)} isOn={(a) => p.launch.some((l) => l.path === a.path)}
        onToggle={(a) => set({ launch: p.launch.some((l) => l.path === a.path) ? p.launch.filter((l) => l.path !== a.path) : [...p.launch, { path: a.path, name: a.name, process: a.process, args: "", close: false }] })} />}

      <Card title={t("WSL et Docker")} icon={<Terminal size={16} />}>
        <Setting title={t("Conteneurs en cours")} desc={p.docker === "pause" ? t("En pause, ils ne consomment plus de processeur mais gardent leur RAM.") : undefined}>
          <Seg value={p.docker} onChange={(docker) => set({ docker })} options={[["keep", t("Garder")], ["stop_idle", t("Arrêter si inactifs")], ["stop", t("Arrêter")], ["pause", t("Mettre en pause")]]} />
        </Setting>
        {p.containers.map((c, i) => (
          <Setting key={`${c.project}${c.name}`} title={c.name} desc={c.project ? t("Projet Compose") : t("Conteneur")}>
            <Seg value={c.op} onChange={(op) => set({ containers: at(p.containers, i, { op }) })} options={[["start", t("Démarrer")], ["pause", t("Mettre en pause")], ["stop", t("Arrêter")], ["keep", t("Garder")]]} />
            <button className="btn sm icon ghost" title={t("Retirer")} onClick={() => set({ containers: cut(p.containers, i) })}><X size={14} /></button>
          </Setting>
        ))}
        {known.length > 0 && (
          <Setting title={t("Règle pour un conteneur précis")}>
            <PillMenu field width={240} label={t("Règle pour un conteneur précis")} value="" onChange={(v) => { const c = known[+v]; if (c) set({ containers: [...p.containers, { ...c, op: "stop" }] }); }}
              options={[{ value: "", label: t("Choisir…") }, ...known.map((c, i) => ({ value: String(i), label: c.name, group: c.project ? t("Projets Compose") : t("Conteneurs") }))]} />
          </Setting>
        )}
        <Setting title="WSL" desc={t("Si un terminal, VS Code ou Claude Code y est ouvert, Atlas demande avant d'arrêter.")}>
          <Seg value={p.wsl} onChange={(wsl) => set({ wsl })} options={[["keep", t("Garder")], ["stop_idle", t("Arrêter si inactif")], ["stop", t("Toujours arrêter")]]} />
        </Setting>
        {p.wsl === "stop" && <div className="note warn">{t("Tout ce qui tourne dans WSL s'arrête sans vérification : terminaux, serveurs, agents.")}</div>}
        {p.wsl !== "keep" && distros.length > 1 && (
          <Setting title={t("Seulement ces distributions")} desc={t("Aucune cochée : toute la VM WSL, ce qui libère le plus de RAM.")}>
            <div className="row wrap">{distros.map((d) => <button key={d} type="button" className={`chip ${p.distros.includes(d) ? "on" : ""}`} aria-pressed={p.distros.includes(d)} onClick={() => set({ distros: p.distros.includes(d) ? p.distros.filter((x) => x !== d) : [...p.distros, d] })}>{d}</button>)}</div>
          </Setting>
        )}
        {(p.wsl === "stop_idle" || p.docker === "stop_idle") && <Setting title={t("Inactif depuis au moins")}><RangeField value={p.idle_minutes} min={5} max={240} step={5} def={30} onChange={(idle_minutes) => set({ idle_minutes })} unit="min" /></Setting>}
        <Setting title={t("Vider le cache WSL")} desc={t("Rien n'est arrêté, le cache disque est rendu à Windows.")}><Switch checked={p.drop_caches} onChange={(drop_caches) => set({ drop_caches })} label={t("Vider le cache WSL")} /></Setting>
      </Card>

      <button type="button" className="btn ghost" style={{ alignSelf: "flex-start" }} aria-expanded={more} onClick={() => setMore(!more)}><ChevronRight size={15} className={`chev ${more ? "open" : ""}`} />{t("Options avancées")}</button>
      {more && <>
      <Card><Setting title={t("Activer sans demander")} desc={t("Depuis la barre des tâches ou le raccourci. Ce qui demande une décision est laissé tel quel.")}><Switch checked={p.no_confirm} onChange={(no_confirm) => set({ no_confirm })} label={t("Activer sans demander")} /></Setting></Card>
      <Card title={t("Commandes personnalisées")} sub={t("Lancées avec vos droits, 60 s maximum. La sortie va dans le journal d'Atlas. L'IA ne peut ni en ajouter ni en lancer.")} icon={<Terminal size={16} />}
        right={<button className="btn sm" onClick={() => set({ commands: [...p.commands, { name: "", line: "", leave: false }] })}><Plus size={14} />{t("Ajouter")}</button>}>
        {p.commands.map((c, i) => (
          <div className="row wrap prof-line" key={i}>
            <input className="input" style={{ flex: "1 1 120px" }} placeholder={t("Nom")} aria-label={t("Nom")} value={c.name} onChange={(e) => set({ commands: at(p.commands, i, { name: e.target.value }) })} />
            <input className="input mono" style={{ flex: "3 1 260px" }} placeholder="powershell -File C:\…\script.ps1" aria-label={t("Commande")} value={c.line} onChange={(e) => set({ commands: at(p.commands, i, { line: e.target.value }) })} />
            <Seg value={c.leave ? "leave" : "enter"} onChange={(v) => set({ commands: at(p.commands, i, { leave: v === "leave" }) })} options={[["enter", t("En entrant")], ["leave", t("En quittant")]]} />
            <button className="btn sm icon ghost" title={t("Retirer")} onClick={() => set({ commands: cut(p.commands, i) })}><X size={14} /></button>
          </div>
        ))}
      </Card>
      </>}

      <div className="prof-save">
        <button className="btn ghost" onClick={onDone}>{t("Annuler")}</button>
        <button className="btn primary" onClick={save}><Save size={15} />{t("Enregistrer")}</button>
      </div>
    </div>
  );
}

export default function Profiles() {
  const t = useT();
  const { settings, update, profile: active } = useSettings();
  const { confirm } = useUi();
  const { info, apps } = useApps();
  const [edit, setEdit] = useState<Profile | null>(takeDraft);
  const [st, setSt] = useState<ProfilesState | null>(null);
  const load = () => { call<ProfilesState>("profiles_state").then(setSt); };
  useEffect(load, [settings.profiles]);
  useEvent("profile-changed", load);
  useEffect(() => {
    const f = () => setEdit(takeDraft());
    addEventListener(DRAFT, f);
    return () => removeEventListener(DRAFT, f);
  }, []);

  const templates: [string, Profile][] = [
    [t("Libère la RAM et le processeur pour le jeu."), blank({ name: t("Jeu"), icon: "game", docker: "stop_idle", wsl: "stop_idle", drop_caches: true })],
    [t("Ouvre vos outils d'un coup."), blank({ name: t("Travail"), icon: "work" })],
    [t("Met les conteneurs en pause."), blank({ name: t("Détente"), icon: "chill", docker: "pause" })],
  ];
  const facts = (p: Profile): [ReactNode, string][] => [
    ...(p.docker !== "keep" || p.containers.length ? [[<Container size={12} />, "Docker"] as [ReactNode, string]] : []),
    ...(p.wsl !== "keep" || p.drop_caches ? [[<Terminal size={12} />, "WSL"] as [ReactNode, string]] : []),
    ...(p.commands.length ? [[<SlidersHorizontal size={12} />, t("{n} commande(s)", { n: p.commands.length })] as [ReactNode, string]] : []),
  ];
  const logos = (p: Profile): [ReactNode, string, { name: string; icon: Parameters<typeof AppLogo>[0]["icon"] }[]][] => {
    const by = (l: string[]) => l.map((n) => ({ name: info(n)?.name ?? n, icon: info(n)?.icon }));
    const launch = p.launch.map((l) => { const a = apps?.installed.find((x) => x.path === l.path) ?? info(l.process); return { name: l.name || a?.name || l.path, icon: a?.icon }; });
    return [[<Rocket size={13} />, t("Lancer"), launch], [<X size={13} />, t("Fermer"), by(p.quit)], [<ShieldCheck size={13} />, t("Toujours en premier"), by(p.protect)], [<Turtle size={13} />, t("Freinées"), by(p.slow)]];
  };
  const remove = async (p: Profile) => {
    if (await confirm({ title: t("Supprimer le profil {name} ?", { name: p.name }), danger: true, confirm: t("Supprimer") })) await update({ profiles: settings.profiles.filter((x) => x.id !== p.id) });
  };

  if (edit) return (
    <div className="page">
      <div className="page-head"><div><h1>{edit.id ? t("Modifier le profil") : t("Nouveau profil")}</h1><p>{t("Rien ne change sur le PC tant que le profil n'est pas activé.")}</p></div></div>
      <Editor start={edit} onDone={() => setEdit(null)} />
    </div>
  );
  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Profils")}</h1><p>{active ? t("Profil actif : {name}", { name: active.name }) : t("Un clic pour fermer, arrêter ou lancer ce qu'il faut selon ce que vous faites.")}</p></div>
        <div className="actions">
          {active && <button className="btn" onClick={() => askProfile("")}><LogOut size={15} />{t("Quitter le profil")}</button>}
          <button className="btn primary" onClick={() => setEdit(blank())}><Plus size={15} />{t("Nouveau profil")}</button>
        </div>
      </div>

      <div className="grid g2">
        {settings.profiles.map((p) => {
          const on = p.id === active?.id, lists = logos(p).filter(([, , l]) => l.length);
          return (
            <div key={p.id} {...styled(p.style, `card prof-card ${on ? "on" : ""}`)}>
              <div className="row" style={{ gap: 14 }}>
                <span className="prof-icon"><ProfileIcon icon={p.icon} size={24} /></span>
                <div className="grow" style={{ minWidth: 0 }}><h2 className="ellipsis">{p.name}</h2>{on ? <span className="badge good run">{t("Actif")}</span> : p.shortcut && <span className="badge"><Keyboard size={12} />{showKeys(p.shortcut)}</span>}</div>
                <button className="btn sm icon ghost" title={t("Supprimer")} aria-label={`${t("Supprimer")} ${p.name}`} onClick={() => remove(p)}><Trash2 size={14} /></button>
              </div>
              <div className="prof-body">
                {lists.map(([icon, label, l]) => (
                  <div className="prof-apps" key={label}><span className="muted">{icon}{label}</span>
                    <span className="row" style={{ gap: 5 }}>{l.slice(0, 7).map((a, i) => <span key={i} title={a.name}><AppLogo small name={a.name} icon={a.icon} /></span>)}{l.length > 7 && <span className="muted">+{l.length - 7}</span>}</span></div>
                ))}
                {facts(p).length > 0 && <div className="row wrap" style={{ gap: 6 }}>{facts(p).map(([icon, text]) => <span className="badge" key={text}>{icon}{text}</span>)}</div>}
                {!lists.length && !facts(p).length && <span className="muted">{t("Ce profil ne change encore rien.")}</span>}
                {st?.shortcuts[p.id] && <div className="note warn">{t("Le raccourci {keys} est déjà pris par une autre app ou un autre profil.", { keys: showKeys(p.shortcut) })}</div>}
              </div>
              <div className="row" style={{ gap: 8 }}>
                <button className="btn primary grow" style={{ justifyContent: "center" }} onClick={() => askProfile(p.id)}><Play size={15} />{on ? t("Réappliquer") : t("Activer")}</button>
                <button className="btn" onClick={() => setEdit(p)}><Pencil size={14} />{t("Modifier")}</button>
              </div>
            </div>
          );
        })}
      </div>
      {settings.profiles.length < 3 && (<>
        <div className="section-title">{t("Partir d'un modèle")}</div>
        <div className="grid g3">
          {templates.filter(([, m]) => !settings.profiles.some((p) => p.icon === m.icon)).map(([desc, m]) => (
            <button key={m.icon} type="button" className="card prof-tpl" onClick={() => setEdit(m)}><span {...styled(m.style, "prof-icon")}><ProfileIcon icon={m.icon} size={22} /></span><span><b>{m.name}</b><small>{desc}</small></span></button>
          ))}
        </div>
      </>)}
    </div>
  );
}
