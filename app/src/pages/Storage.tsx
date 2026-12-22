import { useEffect, useRef, useState } from "react";
import { Ban, CalendarClock, FolderOpen, MousePointerClick, FolderSearch, HardDrive, Loader2, RefreshCw, ScanSearch, Trash2, Usb, Wand2 } from "lucide-react";
import { ago, bytes, call, pct, TreeNode, useEvent } from "../api";
import { useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Meter, PillMenu, useRunner } from "../ui";
import { FileMap } from "../filemap";
import { useActionRunner } from "./Candidates";

type Cache = { path: string; kind: string; size: number; mtime: number };

export default function Storage() {
  const t = useT();
  const snap = useSnap();
  const { settings, update } = useSettings();
  const { run, busy } = useRunner();
  const { exec, busy: busyA } = useActionRunner();
  const [progress, setProgress] = useState<Record<string, number>>({});
  const [selected, setSelected] = useState<string | null>(null);
  const [tree, setTree] = useState<{ ts: number; data: TreeNode } | null>(null);
  const [caches, setCaches] = useState<Record<string, Cache[]>>({});
  const [raised, setRaised] = useState<string | null>(null); // tile whose menu is open, drawn above the rest
  const wanted = useRef<string | null>(null); // target the user asked to see once its scan ends
  const explorer = useRef<HTMLDivElement>(null);
  const open = (target: string) => {
    setSelected(target);
    requestAnimationFrame(() => explorer.current?.scrollIntoView({ behavior: "smooth", block: "start" }));
  };

  const vols = snap?.storage?.volumes ?? [];
  const vhdx = snap?.storage?.vhdx ?? [];
  const scans = snap?.storage?.scans ?? {};
  const running = (snap?.wsl.distros ?? []).filter((d) => d.running && d.version === 2);

  useEffect(() => { call<string[]>("scanning").then((l) => setProgress(Object.fromEntries(l.map((x) => [x, 0])))); }, []);
  useEvent<{ target: string; count: number }>("scan-progress", (p) => setProgress((s) => ({ ...s, [p.target]: p.count })));
  useEvent<{ target: string; error: string | null }>("scan-done", (p) => {
    setProgress((s) => { const n = { ...s }; delete n[p.target]; return n; });
    if (p.error) return;
    if (p.target.startsWith("caches:")) loadCaches(p.target.slice(7));
    else if (wanted.current === p.target) { wanted.current = null; open(p.target); }
  });

  const loadCaches = (d: string) => call<{ data: Cache[] } | null>("get_scan", { key: `caches:${d}` }).then((r) => r && setCaches((c) => ({ ...c, [d]: r.data })));
  useEffect(() => { running.forEach((d) => loadCaches(d.name)); }, [running.length]);
  useEffect(() => {
    if (!selected) return;
    call<{ ts: number; data: TreeNode } | null>("get_scan", { key: `scan:${selected}` }).then(setTree);
  }, [selected, scans[`scan:${selected}`]]);

  const scan = (target: string) => call("scan", { target });
  const mode = (target: string) => settings.scan_modes[target] ?? "manual";
  const setMode = (target: string, m: string) => update({ scan_modes: { ...settings.scan_modes, [target]: m } });
  const isWsl = selected?.startsWith("wsl:");
  const leafPath = (n: TreeNode) => (isWsl ? `wsl:${selected!.slice(4)}:${n.path}` : n.path!);

  // every volume not switched off and not already being scanned; scans run in parallel (the backend skips a target already running)
  const todo = vols.filter((v) => mode(v.mount) !== "off" && progress[v.mount] === undefined);
  const scanAll = () => todo.forEach((v) => { wanted.current = null; scan(v.mount); });

  const ScanBtn = ({ target }: { target: string }) => {
    const p = progress[target];
    return p !== undefined ? (
      <button className="btn sm" disabled><Loader2 size={13} className="spin" />{p ? `${p.toLocaleString()} ${t("fichiers")}` : t("Analyse…")}</button>
    ) : (
      <button className="btn sm" onClick={() => { if (!target.startsWith("caches:")) wanted.current = target; scan(target); }}><ScanSearch size={13} />{t("Analyser")}</button>
    );
  };

  return (
    <div className="page">
      <div className="page-head"><div><h1>{t("Stockage")}</h1><p>{t("Volumes Windows")} · {t("Disques virtuels WSL")} · Docker</p></div>
        <div className="actions">
          <button className="btn primary" disabled={!todo.length} onClick={scanAll} title={t("Lance l'analyse de chaque volume dont l'analyse n'est pas désactivée.")}>
            <ScanSearch size={15} />{t("Tout analyser")}
          </button>
        </div>
      </div>

      <div className="section-title"><HardDrive size={15} />{t("Volumes Windows")}</div>
      <div className="drives">
        {vols.map((v) => {
          const used = v.total - v.free;
          const p = pct(used, v.total);
          const target = v.mount;
          const last = scans[`scan:${target}`];
          const scanning = progress[target] !== undefined;
          const off = mode(target) === "off";
          const click = () => {
            if (scanning) return;
            if (last) open(target);
            else if (!off) { wanted.current = target; scan(target); }
          };
          const R = 26, C = 2 * Math.PI * R;
          return (
            <div key={target} role="button" tabIndex={0} className={`drive ${raised === target ? "raised" : ""} ${selected === target ? "on" : ""} ${p >= 80 ? "bad" : p >= 50 ? "warn" : "good"}`}
              onClick={click} onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); click(); } }}>
              <div className="drive-top">
                <div className="drive-ic">{v.removable ? <Usb size={18} /> : <HardDrive size={18} />}</div>
                <div className="grow" style={{ minWidth: 0 }}>
                  <div className="drive-name">{target.replace(/\\$/, "")}<span className="ellipsis">{v.label || t("Disque local")}</span></div>
                  <div className="drive-sub">{v.fs}{v.kind && v.kind !== "Unknown(-1)" ? ` · ${v.kind}` : ""}{v.removable ? " · USB" : ""}</div>
                </div>
                <svg className="ring" width="64" height="64" viewBox="0 0 64 64" aria-label={`${Math.round(p)} %`}>
                  <circle cx="32" cy="32" r={R} className="track" />
                  <circle cx="32" cy="32" r={R} className="val" strokeDasharray={`${(p / 100) * C} ${C}`} transform="rotate(-90 32 32)" />
                  <text x="32" y="36" textAnchor="middle">{Math.round(p)}%</text>
                </svg>
              </div>
              <div className="drive-stats">
                <div><b>{bytes(v.free)}</b><span>{t("libres")}</span></div>
                <div><b>{bytes(used)}</b><span>{t("utilisés")}</span></div>
                <div><b>{bytes(v.total)}</b><span>{t("au total")}</span></div>
              </div>
              <div className="drive-foot" onClick={(e) => e.stopPropagation()}>
                <span className={`drive-status ${last ? "ok" : ""}`} onClick={click}>
                  {scanning ? <><Loader2 size={13} className="spin" />{progress[target] ? `${progress[target].toLocaleString()} ${t("fichiers")}` : t("Analyse…")}</>
                    : last ? <><FolderSearch size={13} />{t("Analysé il y a {t}", { t: ago(last) })}</>
                    : off ? t("Analyse désactivée")
                    : <><ScanSearch size={13} />{t("Cliquer pour analyser")}</>}
                </span>
                <span className="grow" />
                <PillMenu label={t("Analyse")} value={mode(target)} onChange={(m) => setMode(target, m)} onOpenChange={(o) => setRaised(o ? target : null)}
                  options={[
                    { value: "manual", icon: <MousePointerClick size={13} />, label: t("Manuelle"), hint: t("quand vous cliquez") },
                    { value: "scheduled", icon: <CalendarClock size={13} />, label: t("Planifiée"), hint: t("toutes les {n} h", { n: settings.scan_every_hours }) },
                    { value: "off", icon: <Ban size={13} />, label: t("Désactivée"), hint: t("aucune analyse") },
                  ]} />
                {last && !off && (
                  <button className="btn sm ghost icon" disabled={scanning} title={t("Relancer l'analyse")} onClick={() => { wanted.current = target; scan(target); }}>
                    <RefreshCw size={13} className={scanning ? "spin" : ""} />
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      <div ref={explorer} style={{ scrollMarginTop: 16 }} />
      <Card className="mt" title={t("Explorateur")} sub={selected ? `${selected} · ${tree ? t("Analysé il y a {t}", { t: ago(tree.ts) }) : ""}` : undefined} icon={<FolderSearch size={16} />}>
        {selected && tree && tree.data.dir === undefined && <div className="note warn" style={{ marginBottom: 10 }}>{t("Analyse faite avec une ancienne version : relancez-la pour voir tous les fichiers.")}</div>}
        {selected && tree ? (
          <FileMap root={tree.data} height={540}
            onExpand={(n) => call<TreeNode>("scan_dir", { distro: isWsl ? selected!.slice(4) : null, path: n.path, size: n.size })}
            actions={(n) => n.path && (
              <>
                <button className="btn sm ghost" onClick={() => call("open_path", { path: leafPath(n) })}><FolderOpen size={13} />{t("Afficher dans l'explorateur")}</button>
                {!isWsl && (
                  <button className="btn sm danger" disabled={busy === `tr${n.path}`} onClick={() => run(`tr${n.path}`, () => call("trash_path", { path: n.path }), {
                    confirm: { title: t("Mettre {name} à la corbeille ?", { name: n.name }), body: `${n.path} — ${bytes(n.size)}. ${t("Vous pourrez le restaurer depuis la Corbeille Windows.")}`, danger: true, confirm: t("Mettre à la corbeille") },
                  })}><BusyIcon on={busy === `tr${n.path}`} icon={<Trash2 size={13} />} />{t("Corbeille")}</button>
                )}
              </>
            )} />
        ) : (
          <Empty icon={<FolderSearch size={24} />} title={t("Explorateur")}>{t("Choisissez un volume ou une distribution analysés.")}</Empty>
        )}
      </Card>

      <div className="mt">
        <Card title={t("Disques virtuels WSL")} icon={<HardDrive size={16} />}>
          <div className="stack" style={{ gap: 16 }}>
            {vhdx.map((v) => {
              const isDistro = v.owner !== "docker-desktop-data";
              const dRunning = running.some((d) => d.name === v.owner);
              const last = scans[`scan:wsl:${v.owner}`];
              return (
                <div key={v.path}>
                  <div className="row" style={{ marginBottom: 7 }}>
                    <b style={{ fontSize: 14 }}>{v.owner}</b>
                    {v.sparse ? <span className="badge good">sparse</span> : <span className="badge">{t("Mode sparse")} : off</span>}
                    <span className="grow" />
                    <span className="muted">{t("Sur le disque Windows")} <b style={{ color: "var(--text)" }}>{bytes(v.allocated)}</b></span>
                  </div>
                  <Meter total={v.allocated} parts={[[v.used ?? 0, "m1"], [v.reclaimable ?? 0, "warn"]]} />
                  <div className="legend" style={{ marginTop: 8 }}>
                    <span><i className="sw s1" />{t("Utilisé dedans")} <b>{bytes(v.used)}</b></span>
                    <span><i className="sw" style={{ background: "var(--warn)" }} />{t("Récupérable")} <b>{bytes(v.reclaimable)}</b></span>
                  </div>
                  <div className="row wrap" style={{ marginTop: 10, gap: 6 }}>
                    {isDistro && !v.sparse && (
                      <button className="btn sm" disabled={busyA === `sp${v.owner}`} onClick={() => exec(`sp${v.owner}`, { type: "sparse", distro: v.owner }, v.owner)}>
                        <BusyIcon on={busyA === `sp${v.owner}`} icon={<Wand2 size={13} />} />{t("Activer sparse")}
                      </button>
                    )}
                    {isDistro && v.sparse && dRunning && (
                      <button className="btn sm" disabled={busy === `trim${v.owner}`} onClick={() => run(`trim${v.owner}`, () => call<string>("fstrim", { distro: v.owner }), { done: (o) => o.trim().split("\n").pop() })}>
                        <BusyIcon on={busy === `trim${v.owner}`} icon={<Wand2 size={13} />} />{t("Rendre la place (fstrim)")}
                      </button>
                    )}
                    <button className="btn sm danger" disabled={busyA === `cp${v.path}`} onClick={() => exec(`cp${v.path}`, { type: "compact", path: v.path }, v.owner)}>
                      <BusyIcon on={busyA === `cp${v.path}`} icon={<HardDrive size={13} />} />{t("Compacter")}
                    </button>
                    <span className="grow" />
                    {isDistro && dRunning && <ScanBtn target={`wsl:${v.owner}`} />}
                    {last && <button className="btn sm ghost" onClick={() => open(`wsl:${v.owner}`)}><FolderOpen size={13} />{t("Ouvrir")}</button>}
                  </div>
                </div>
              );
            })}
          </div>
        </Card>
      </div>


      <Card className="mt" title={t("Caches de développement")} sub={t("node_modules, target/, .venv, ~/.cache… dans les dossiers personnels des distributions.")} icon={<Trash2 size={16} />}>
        {running.length === 0 && <Empty icon={<FolderSearch size={24} />} title={t("WSL ne tourne pas")} />}
        {running.map((d) => {
          const list = [...(caches[d.name] ?? [])].sort((a, b) => b.size - a.size);
          return (
            <div key={d.name} style={{ marginBottom: 12 }}>
              <div className="row" style={{ marginBottom: 6 }}>
                <b>{d.name}</b>
                <span className="muted">{list.length ? bytes(list.reduce((a, c) => a + c.size, 0)) : ""}</span>
                <span className="grow" />
                <ScanBtn target={`caches:${d.name}`} />
              </div>
              {list.length > 0 && (
                <table className="table">
                  <tbody>
                    {list.slice(0, 30).map((c) => (
                      <tr key={c.path}>
                        <td><span className="badge acc">{c.kind}</span></td>
                        <td className="mono ellipsis" title={c.path} style={{ maxWidth: 480 }}>{c.path}</td>
                        <td className="muted">{t("Modifié il y a {t}", { t: ago(c.mtime) })}</td>
                        <td className="num">{bytes(c.size)}</td>
                        <td className="acts">
                          <button className="btn sm danger" disabled={busyA === c.path} onClick={() => exec(c.path, { type: "clean", distro: d.name, path: c.path }, c.path, () => loadCaches(d.name))}>
                            <BusyIcon on={busyA === c.path} icon={<Trash2 size={13} />} />{t("Nettoyer")}
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          );
        })}
      </Card>
    </div>
  );
}
