import { Fragment, useState } from "react";
import { ChevronRight, Cog, Cpu, Eraser, Power, ServerOff, Terminal, X } from "lucide-react";
import { bytes, call, duration, PerDistro, TreeNode } from "../api";
import { useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, Empty, Meter, TreemapView, useRunner } from "../ui";

function DistroCard({ d }: { d: PerDistro }) {
  const t = useT();
  const { run, busy } = useRunner();
  const [open, setOpen] = useState<string | null>(null);
  const [tab, setTab] = useState<"groups" | "services">("groups");
  if (!d.ok) return <Card title={d.name} icon={<Terminal size={16} />}><div className="note warn">{d.error}</div></Card>;
  const total = d.groups.reduce((a, g) => a + g.rss, 0);
  return (
    <Card flush title={d.name} sub={`${bytes(total)} · ${d.groups.reduce((a, g) => a + g.count, 0)} ${t("Processus").toLowerCase()}`} icon={<Terminal size={16} />}
      right={
        <button className="btn sm" disabled={busy === "term"} onClick={() => run("term", () => call("distro_terminate", { name: d.name }), {
          confirm: { title: t("Arrêter {name} ?", { name: d.name }), body: t("Tous les processus de la distribution seront arrêtés (terminaux, serveurs, VS Code distant…)."), danger: true },
        })}><BusyIcon on={busy === "term"} icon={<Power size={14} />} />{t("Arrêter la distribution")}</button>
      }>
      <div className="tabs" style={{ padding: "0 18px", marginTop: 12, marginBottom: 0 }}>
        <button className={tab === "groups" ? "on" : ""} onClick={() => setTab("groups")}><Cpu size={14} />{t("Processus par famille")}</button>
        <button className={tab === "services" ? "on" : ""} onClick={() => setTab("services")}><Cog size={14} />{t("Services systemd")}<span className="badge">{d.services.length}</span></button>
      </div>
      {tab === "groups" ? (
        <table className="table">
          <thead><tr><th>{t("Famille")}</th><th className="num">{t("Processus")}</th><th className="num">{t("Temps CPU")}</th><th className="num">RAM</th><th /></tr></thead>
          <tbody>
            {d.groups.slice(0, 25).map((g) => (
              <Fragment key={g.name}>
                <tr onClick={() => setOpen(open === g.name ? null : g.name)} style={{ cursor: "pointer" }}>
                  <td><span className="row" style={{ gap: 6 }}><ChevronRight size={14} className={`chev ${open === g.name ? "open" : ""}`} /><span className="name">{t(g.name)}</span></span></td>
                  <td className="num">{g.count}</td>
                  <td className="num muted">{duration(g.cpu)}</td>
                  <td className="num"><div className="cell-bar"><Meter thin total={d.groups[0].rss} parts={[[g.rss, "m2"]]} />{bytes(g.rss)}</div></td>
                  <td />
                </tr>
                {open === g.name && g.procs.map((p) => (
                  <tr key={p.pid} style={{ background: "var(--surface-2)" }}>
                    <td style={{ paddingLeft: 38 }}><div className="mono ellipsis" title={p.cmd} style={{ maxWidth: 520 }}>{p.cmd || p.name}</div></td>
                    <td className="num muted mono">{p.pid}</td>
                    <td className="num muted">{duration(p.cpu)}</td>
                    <td className="num">{bytes(p.rss)}</td>
                    <td className="acts">
                      <button className="btn sm danger icon" title={t("Tuer")} disabled={busy === `k${p.pid}`} onClick={(e) => {
                        e.stopPropagation();
                        run(`k${p.pid}`, () => call("kill_process", { distro: d.name, pid: p.pid, force: false }), {
                          confirm: { title: t("Tuer le processus {pid} ?", { pid: `${p.pid} (${p.name})` }), body: t("Le processus reçoit SIGTERM et peut perdre son travail non sauvegardé."), danger: true },
                        });
                      }}><BusyIcon on={busy === `k${p.pid}`} icon={<X size={14} />} /></button>
                    </td>
                  </tr>
                ))}
              </Fragment>
            ))}
          </tbody>
        </table>
      ) : (
        <table className="table">
          <thead><tr><th>{t("Service")}</th><th className="num">{t("Anonyme")}</th><th className="num">{t("Cache")}</th><th className="num">RAM</th><th /></tr></thead>
          <tbody>
            {d.services.filter((s) => s.mem > 0).slice(0, 40).map((s) => (
              <tr key={s.name}>
                <td className="name">{s.name}</td>
                <td className="num">{bytes(s.anon)}</td>
                <td className="num muted">{bytes(s.file)}</td>
                <td className="num"><div className="cell-bar"><Meter thin total={d.services[0].mem} parts={[[s.anon, "m2"], [s.file, "m3"]]} />{bytes(s.mem)}</div></td>
                <td className="acts">
                  {s.name.endsWith(".service") && (
                    <>
                      <button className="btn sm" disabled={busy === `s${s.name}`} onClick={() => run(`s${s.name}`, () => call("systemctl", { distro: d.name, unit: s.name, action: "stop" }), {
                        confirm: { title: t("Arrêter le service {name} ?", { name: s.name }), body: t("Le service s'arrête maintenant ; il redémarrera au prochain lancement de la distribution s'il est activé.") },
                      })}>{t("Arrêter")}</button>
                      <button className="btn sm danger" disabled={busy === `d${s.name}`} onClick={() => run(`d${s.name}`, () => call("systemctl", { distro: d.name, unit: s.name, action: "disable" }), {
                        confirm: { title: t("Désactiver {name} au démarrage ?", { name: s.name }), body: t("Le service ne démarrera plus avec la distribution. Vous pourrez le réactiver avec systemctl enable."), danger: true },
                      })}>{t("Désactiver")}</button>
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}

export default function Memory() {
  const t = useT();
  const snap = useSnap();
  const { run, busy } = useRunner();
  const vm = snap?.wsl.vm;
  const per = snap?.wsl.per_distro ?? [];

  const tree: TreeNode = {
    name: t("VM WSL"), path: null, size: vm ? vm.total - vm.free : 0,
    children: [
      ...per.filter((d) => d.ok).map((d) => ({
        name: d.name, path: null, size: d.groups.reduce((a, g) => a + g.rss, 0),
        children: d.groups.map((g) => ({ name: t(g.name), path: null, size: g.rss, children: g.procs.map((p) => ({ name: `${p.name} (${p.pid})`, path: null, size: p.rss })) })),
      })),
      ...(vm ? [{ name: t("Cache disque"), path: null, size: vm.cache }] : []),
    ],
  };

  return (
    <div className="page">
      <div className="page-head">
        <div><h1>{t("Mémoire")}</h1><p>{t("Machine virtuelle WSL")}</p></div>
        <div className="actions">
          <button className="btn" disabled={!vm || busy === "drop"} onClick={() => run("drop", () => call("drop_caches", { level: 3 }), {
            confirm: { title: t("Vider le cache WSL ?"), body: t("Linux libère le cache disque de la VM. Rien n'est arrêté ; les prochains accès disque seront un peu plus lents le temps que le cache se reconstruise.") },
            done: () => t("Cache vidé"),
          })}><BusyIcon on={busy === "drop"} icon={<Eraser size={15} />} />{t("Vider le cache")}</button>
        </div>
      </div>

      {!snap?.wsl.installed ? (
        <Card><Empty icon={<ServerOff size={24} />} title={t("WSL n'est pas installé")} /></Card>
      ) : !vm ? (
        <Card>
          <Empty icon={<ServerOff size={24} />} title={t("WSL ne tourne pas")}>{t("Aucune distribution n'est démarrée.")}</Empty>
        </Card>
      ) : (
        <div className="stack">
          <Card title={t("Machine virtuelle WSL")} sub={`${bytes(vm.total)}`}>
            <Meter total={vm.total} parts={[[vm.real, "m2"], [vm.cache, "m3"]]} label={t("Machine virtuelle WSL")} />
            <div className="legend">
              <span><i className="sw s2" />{t("Programmes")} <b>{bytes(vm.real)}</b></span>
              <span><i className="sw s3" />{t("Cache disque")} <b>{bytes(vm.cache)}</b></span>
              <span><i className="sw free" />{t("Libre")} <b>{bytes(vm.free)}</b></span>
              <span className="muted">{t("Swap utilisé")} <b>{bytes(vm.swap_used)}</b> / {bytes(vm.swap_total)}</span>
            </div>
          </Card>
          <Card title={t("Distributions")}>
            <div className="row wrap" style={{ gap: 8 }}>
              {snap.wsl.distros.map((d) => (
                <span key={d.name} className={`badge ${d.running ? "good run" : ""}`} style={{ padding: "5px 11px", fontSize: 12.5 }}>
                  {d.name} · {d.running ? t("Démarrée") : t("Arrêtée")}{d.version === 1 ? " · WSL1" : ""}
                </span>
              ))}
            </div>
          </Card>
          <Card title={t("Carte de la mémoire")}>
            <TreemapView root={tree} height={320} />
          </Card>
          {per.map((d) => <DistroCard key={d.name} d={d} />)}
        </div>
      )}
    </div>
  );
}
