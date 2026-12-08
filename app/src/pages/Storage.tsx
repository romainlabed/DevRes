import { useEffect, useState } from "react";
import { FolderOpen, FolderSearch, HardDrive, Loader2, ScanSearch, Trash2, Wand2 } from "lucide-react";
import { ago, bytes, call, pct, TreeNode, useEvent } from "../api";
import { useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Meter, TreemapView, useRunner } from "../ui";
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
    else setSelected(p.target);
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

  const ScanBtn = ({ target }: { target: string }) => {
    const p = progress[target];
    return p !== undefined ? (
      <button className="btn sm" disabled><Loader2 size={13} className="spin" />{p ? `${p.toLocaleString()} ${t("fichiers")}` : t("Analyse…")}</button>
    ) : (
      <button className="btn sm" onClick={() => scan(target)}><ScanSearch size={13} />{t("Analyser")}</button>
    );
  };

  return (
    <div className="page">
      <div className="page-head"><div><h1>{t("Stockage")}</h1><p>{t("Volumes Windows")} · {t("Disques virtuels WSL")} · Docker</p></div></div>

      <div className="grid g2">
        <Card title={t("Volumes Windows")} icon={<HardDrive size={16} />}>
          <div className="stack" style={{ gap: 16 }}>
            {vols.map((v) => {
              const used = v.total - v.free;
              const p = pct(used, v.total);
              const last = scans[`scan:${v.mount}`];
              return (
                <div key={v.mount}>
                  <div className="row" style={{ marginBottom: 7 }}>
                    <b style={{ fontSize: 14 }}>{v.mount}</b>
                    <span className="muted ellipsis">{v.label || v.fs}</span>
                    <span className="badge">{v.fs}{v.kind !== "Unknown(-1)" && v.kind ? ` · ${v.kind}` : ""}{v.removable ? " · USB" : ""}</span>
                    <span className="grow" />
                    <span className="muted">{bytes(v.free)} {t("libres sur")} {bytes(v.total)}</span>
                  </div>
                  <Meter total={v.total} parts={[[used, p > 90 ? "bad" : p > 80 ? "warn" : "acc"]]} />
                  <div className="row" style={{ marginTop: 8 }}>
                    <span className="muted" style={{ fontSize: 12 }}>{last ? t("Analysé il y a {t}", { t: ago(last) }) : t("Jamais analysé")}</span>
                    <span className="grow" />
                    <select className="select" style={{ height: 27, fontSize: 12.5 }} value={mode(v.mount)} onChange={(e) => setMode(v.mount, e.target.value)} aria-label={t("Analyse")}>
                      <option value="manual">{t("Manuelle")}</option>
                      <option value="scheduled">{t("Planifiée")} · {t("toutes les {n} h", { n: settings.scan_every_hours })}</option>
                      <option value="off">{t("Désactivée")}</option>
                    </select>
                    {mode(v.mount) !== "off" && <ScanBtn target={v.mount} />}
                    {last && <button className="btn sm ghost" onClick={() => setSelected(v.mount)}><FolderOpen size={13} />{t("Ouvrir")}</button>}
                  </div>
                </div>
              );
            })}
          </div>
        </Card>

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
                    {last && <button className="btn sm ghost" onClick={() => setSelected(`wsl:${v.owner}`)}><FolderOpen size={13} />{t("Ouvrir")}</button>}
                  </div>
                </div>
              );
            })}
          </div>
        </Card>
      </div>

      <Card className="mt" title={t("Explorateur")} sub={selected ? `${selected} · ${tree ? t("Analysé il y a {t}", { t: ago(tree.ts) }) : ""}` : undefined} icon={<FolderSearch size={16} />}>
        {selected && tree ? (
          <TreemapView root={tree.data} height={420} onLeaf={(n) => {
            if (!n.path) return;
            if (isWsl) { call("open_path", { path: leafPath(n) }); return; }
            run(`tr${n.path}`, () => call("trash_path", { path: n.path }), {
              confirm: { title: t("Mettre {name} à la corbeille ?", { name: n.name }), body: `${n.path} — ${bytes(n.size)}. ${t("Vous pourrez le restaurer depuis la Corbeille Windows.")}`, danger: true, confirm: t("Mettre à la corbeille") },
            });
          }} />
        ) : (
          <Empty icon={<FolderSearch size={24} />} title={t("Explorateur")}>{t("Choisissez un volume ou une distribution analysés.")}</Empty>
        )}
        {selected && tree && !isWsl && <div className="note" style={{ marginTop: 10 }}><Trash2 size={14} />{t("Mettre à la corbeille")} : clic sur un fichier · <button className="btn sm ghost" onClick={() => call("open_path", { path: tree.data.path })}>{t("Afficher dans l'explorateur")}</button></div>}
      </Card>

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
