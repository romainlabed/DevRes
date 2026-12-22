import { useState } from "react";
import { Box, Boxes, Database, Image, Layers, Play, RefreshCw, Square, Trash2 } from "lucide-react";
import { ago, bytes, call, Engine } from "../api";
import { useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Meter, Stat, useRunner } from "../ui";
import { useActionRunner } from "./Candidates";

function EngineView({ e }: { e: Engine }) {
  const t = useT();
  const { exec, busy } = useActionRunner();
  const { run, busy: busy2 } = useRunner();
  const [tab, setTab] = useState<"containers" | "images" | "volumes" | "build">("containers");
  const cs = e.containers ?? [];
  const df = e.df;
  const sizeRw = (id: string) => df?.containers.find((c) => c.id === id)?.size_rw ?? null;
  const maxMem = Math.max(1, ...cs.map((c) => c.mem));
  const act = (kind: string, id: string, op: string, label: string) =>
    exec(`${kind}${id}${op}`, { type: "docker", engine: e.id, kind, id, op }, label);
  const projects = [...new Set(cs.filter((c) => c.project && c.state === "running").map((c) => c.project!))];
  const unusedBuild = (df?.build_cache ?? []).filter((b) => !b.in_use).reduce((a, b) => a + b.size, 0);

  return (
    <div className="stack">
      <div className="grid g4">
        <Stat label={t("Conteneurs")} icon={<Box size={15} />} value={cs.reduce((a, c) => a + c.anon, 0)} hint={`${cs.filter((c) => c.state === "running").length} / ${cs.length} ${t("En cours").toLowerCase()} · ${t("Mémoire réelle").toLowerCase()}`} />
        <Stat label={t("Images")} icon={<Image size={15} />} value={df?.layers_size} hint={`${df?.images.length ?? "—"} ${t("Images").toLowerCase()}`} />
        <Stat label={t("Volumes")} icon={<Database size={15} />} value={df?.volumes.reduce((a, v) => a + Math.max(0, v.size), 0)} hint={`${df?.volumes.length ?? "—"} ${t("Volumes").toLowerCase()}`} />
        <Stat label={t("Cache de build")} icon={<Layers size={15} />} value={df?.build_cache.reduce((a, b) => a + b.size, 0)} hint={`${bytes(unusedBuild)} ${t("Inutilisée").toLowerCase()}`} />
      </div>

      <Card flush>
        <div className="row" style={{ padding: "12px 18px 0" }}>
          <div className="tabs grow" style={{ marginBottom: 0 }}>
            <button className={tab === "containers" ? "on" : ""} onClick={() => setTab("containers")}><Box size={14} />{t("Conteneurs")}<span className="badge">{cs.length}</span></button>
            <button className={tab === "images" ? "on" : ""} onClick={() => setTab("images")}><Image size={14} />{t("Images")}<span className="badge">{df?.images.length ?? "…"}</span></button>
            <button className={tab === "volumes" ? "on" : ""} onClick={() => setTab("volumes")}><Database size={14} />{t("Volumes")}<span className="badge">{df?.volumes.length ?? "…"}</span></button>
            <button className={tab === "build" ? "on" : ""} onClick={() => setTab("build")}><Layers size={14} />{t("Cache de build")}</button>
          </div>
          <span className="muted" style={{ fontSize: 12 }}>{e.df_ts ? t("Tailles calculées il y a {t}", { t: ago(e.df_ts) }) : t("Calcul des tailles en cours…")}</span>
          <button className="btn ghost sm icon" title={t("Recalculer les tailles")} disabled={busy2 === "df"} onClick={() => run("df", () => call("docker_refresh_df"))}>
            <BusyIcon on={busy2 === "df"} icon={<RefreshCw size={14} />} />
          </button>
        </div>

        {tab === "containers" && (
          <>
            {projects.length > 0 && (
              <div className="row wrap" style={{ padding: "12px 18px 0", gap: 8 }}>
                {projects.map((p) => (
                  <button key={p} className="btn sm" onClick={() => exec(`p${p}`, { type: "docker", engine: e.id, kind: "project", id: p, op: "stop" }, p)}>
                    <Square size={12} />{t("Arrêter le projet")} <b>{p}</b>
                  </button>
                ))}
              </div>
            )}
            <div className="table-scroll"><table className="table">
              <thead><tr><th>{t("Nom")}</th><th>{t("Projet")}</th><th>{t("État")}</th><th className="num">{t("Mémoire réelle")}</th><th className="num">{t("Cache")}</th><th className="num">{t("Disque")}</th><th /></tr></thead>
              <tbody>
                {cs.map((c) => {
                  const running = c.state === "running";
                  return (
                    <tr key={c.id}>
                      <td className="grow"><div className="name ellipsis" title={c.name}>{c.name}</div><div className="muted mono ellipsis" title={c.image}>{c.image}</div></td>
                      <td className="muted"><div className="ellipsis" style={{ maxWidth: 130 }} title={c.project ?? ""}>{c.project ?? "—"}</div></td>
                      <td><span className={`badge ${running ? "good run" : ""}`}>{c.status}</span></td>
                      <td className="num">{running ? <div className="cell-bar"><Meter thin total={maxMem} parts={[[c.anon, "m1"], [c.file, "m3"]]} /><span>{bytes(c.anon)}</span></div> : "—"}</td>
                      <td className="num muted">{running ? bytes(c.file) : "—"}</td>
                      <td className="num muted">{bytes(sizeRw(c.id))}</td>
                      <td className="acts">
                        {running ? (
                          <button className="btn sm" disabled={busy === `container${c.id}stop`} onClick={() => act("container", c.id, "stop", c.name)}>
                            <BusyIcon on={busy === `container${c.id}stop`} icon={<Square size={12} />} />{t("Arrêter")}
                          </button>
                        ) : (
                          <>
                            <button className="btn sm" disabled={busy === `container${c.id}start`} onClick={() => run(`s${c.id}`, () => call("docker_action", { engine: e.id, kind: "container", id: c.id, op: c.state === "paused" ? "unpause" : "start" }))}>
                              <Play size={12} />{t("Démarrer")}
                            </button>
                            <button className="btn sm danger icon" title={t("Supprimer")} onClick={() => act("container", c.id, "remove", c.name)}><Trash2 size={14} /></button>
                          </>
                        )}
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table></div>
          </>
        )}

        {tab === "images" && (
          <div className="table-scroll"><table className="table">
            <thead><tr><th>{t("Image")}</th><th>{t("Utilisée par")}</th><th>{t("Créée")}</th><th className="num">{t("Taille")}</th><th /></tr></thead>
            <tbody>
              {[...(df?.images ?? [])].sort((a, b) => b.size - a.size).map((i) => {
                const tag = i.tags?.[0] && i.tags[0] !== "<none>:<none>" ? i.tags[0] : i.id.slice(7, 19);
                return (
                  <tr key={i.id}>
                    <td className="grow"><div className="name mono ellipsis" title={tag}>{tag}</div></td>
                    <td>{i.containers > 0 ? <span className="badge acc">{i.containers} {t("Conteneurs").toLowerCase()}</span> : <span className="badge warn">{t("Inutilisée")}</span>}</td>
                    <td className="muted">{ago(i.created)}</td>
                    <td className="num">{bytes(i.size)}</td>
                    <td className="acts"><button className="btn sm danger icon" title={t("Supprimer")} disabled={i.containers > 0} onClick={() => act("image", i.id, "remove", tag)}><Trash2 size={14} /></button></td>
                  </tr>
                );
              })}
            </tbody>
          </table></div>
        )}

        {tab === "volumes" && (
          <div className="table-scroll"><table className="table">
            <thead><tr><th>{t("Nom")}</th><th>{t("Projet")}</th><th>{t("Utilisée par")}</th><th className="num">{t("Taille")}</th><th /></tr></thead>
            <tbody>
              {[...(df?.volumes ?? [])].sort((a, b) => b.size - a.size).map((v) => (
                <tr key={v.name}>
                  <td className="grow"><div className="name mono ellipsis" title={v.name}>{v.name}</div></td>
                  <td className="muted">{v.project ?? "—"}</td>
                  <td>{v.refs > 0 ? <span className="badge acc">{v.refs} {t("Conteneurs").toLowerCase()}</span> : <span className="badge warn">{t("Inutilisée")}</span>}</td>
                  <td className="num">{bytes(Math.max(0, v.size))}</td>
                  <td className="acts"><button className="btn sm danger icon" title={t("Supprimer")} disabled={v.refs > 0} onClick={() => act("volume", v.name, "remove", v.name)}><Trash2 size={14} /></button></td>
                </tr>
              ))}
            </tbody>
          </table></div>
        )}

        {tab === "build" && (
          <div style={{ padding: 18 }}>
            <div className="row">
              <div className="grow">
                <div className="name">{t("Cache de build")}</div>
                <div className="muted">{(df?.build_cache ?? []).length} entrées · {bytes(unusedBuild)} {t("Inutilisée").toLowerCase()}</div>
              </div>
              <button className="btn danger" disabled={!unusedBuild} onClick={() => act("build_cache", "all", "prune", t("Cache de build"))}><Trash2 size={14} />{t("Nettoyer")}</button>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

export default function Docker() {
  const t = useT();
  const snap = useSnap();
  const engines = snap?.docker?.engines ?? [];
  const [sel, setSel] = useState(0);
  const e = engines[Math.min(sel, engines.length - 1)];
  return (
    <div className="page">
      <div className="page-head">
        <div><h1>Docker</h1><p>{engines.map((x) => x.label).join(" · ") || t("Aucun moteur")}</p></div>
        {engines.length > 1 && (
          <div className="actions seg">
            {engines.map((x, i) => <button key={x.id} className={i === sel ? "on" : ""} onClick={() => setSel(i)}>{x.label}</button>)}
          </div>
        )}
      </div>
      {!snap ? <div className="skeleton" style={{ height: 300 }} />
        : !e ? <Card><Empty icon={<Boxes size={24} />} title={t("Docker n'est pas détecté")}>{t("Ni Docker Desktop ni dockerd dans une distribution WSL démarrée.")}</Empty></Card>
        : e.error ? <Card><div className="note warn">{e.error}</div></Card>
        : <EngineView e={e} />}
    </div>
  );
}
