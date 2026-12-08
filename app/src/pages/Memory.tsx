import { Fragment, useEffect, useMemo, useState } from "react";
import { Area, AreaChart, CartesianGrid, ResponsiveContainer, Tooltip, XAxis, YAxis } from "recharts";
import { Archive, ArrowRight, ChevronRight, Cog, Container, Cpu, MemoryStick, Monitor, Power, Search, ServerOff, Terminal, X } from "lucide-react";
import { bytes, call, duration, pct, PerDistro, Sample, TreeNode } from "../api";
import { useNav, useSettings, useSnap } from "../App";
import { useT } from "../i18n";
import { BusyIcon, Card, ChartTip, Empty, Meter, Seg, Stat, TreemapView, useRunner } from "../ui";
import { FreeRamTile, RANGES } from "./Overview";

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

function WslHistory() {
  const t = useT();
  const { settings } = useSettings();
  const [range, setRange] = useState("24h");
  const [hist, setHist] = useState<Sample[]>([]);
  useEffect(() => {
    const load = () => call<Sample[]>("history", { secs: RANGES[range] }).then(setHist);
    load();
    const id = setInterval(load, 30000);
    return () => clearInterval(id);
  }, [range]);
  const locale = settings.language === "fr" ? "fr-FR" : "en-US";
  const fmtTs = (ts: number) =>
    new Date(ts * 1000).toLocaleString(locale, RANGES[range] > 86400 ? { day: "2-digit", month: "short", hour: "2-digit" } : { hour: "2-digit", minute: "2-digit" });
  // Docker containers live inside the WSL VM: split them out of "programs" so the stack adds up.
  const chart = hist.map((s) => ({ ts: s.ts, real: Math.max(0, s.wsl_real - s.docker_mem), docker: s.docker_mem, cache: s.wsl_cache }));
  return (
    <Card title={t("Historique WSL et Docker")} right={<Seg value={range} onChange={setRange} options={Object.keys(RANGES).map((k) => [k, settings.language === "en" ? k.replace("j", "d") : k])} />}>
      {chart.length < 2 ? (
        <Empty icon={<MemoryStick size={24} />} title={t("Pas encore d'historique")}>{t("Les mesures s'accumulent toutes les 30 s.")}</Empty>
      ) : (
        <>
          <div style={{ height: 250 }}>
            <ResponsiveContainer>
              <AreaChart data={chart} margin={{ top: 6, right: 6, left: 0, bottom: 0 }}>
                <CartesianGrid stroke="var(--grid)" vertical={false} />
                <XAxis dataKey="ts" tickFormatter={fmtTs} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} minTickGap={40} />
                <YAxis tickFormatter={(v) => bytes(v, 0)} tick={{ fill: "var(--text-3)", fontSize: 11 }} axisLine={false} tickLine={false} width={58} />
                <Tooltip content={<ChartTip fmt={fmtTs} />} cursor={{ stroke: "var(--border-strong)" }} />
                <Area type="monotone" dataKey="real" name={t("Programmes WSL")} stackId="1" stroke="var(--s2)" strokeWidth={2} fill="var(--s2)" fillOpacity={0.22} />
                <Area type="monotone" dataKey="docker" name={t("Conteneurs Docker")} stackId="1" stroke="var(--s1)" strokeWidth={2} fill="var(--s1)" fillOpacity={0.22} />
                <Area type="monotone" dataKey="cache" name={t("Cache WSL (récupérable)")} stackId="1" stroke="var(--s3)" strokeWidth={2} fill="var(--s3)" fillOpacity={0.22} />
              </AreaChart>
            </ResponsiveContainer>
          </div>
          <div className="legend">
            <span><i className="sw s2" />{t("Programmes WSL")}</span>
            <span><i className="sw s1" />{t("Conteneurs Docker")}</span>
            <span><i className="sw s3" />{t("Cache WSL (récupérable)")}</span>
          </div>
        </>
      )}
    </Card>
  );
}

type Sort = "mem" | "cpu" | "name";

function WindowsProcesses() {
  const t = useT();
  const groups = useSnap()?.windows?.groups ?? [];
  const [q, setQ] = useState("");
  const [sort, setSort] = useState<Sort>("mem");
  const [open, setOpen] = useState<string | null>(null);
  const rows = useMemo(() => {
    const f = q.trim().toLowerCase();
    const v = groups.filter((g) => !f || g.name.toLowerCase().includes(f) || g.procs.some((p) => String(p.pid) === f));
    return [...v].sort((a, b) => (sort === "name" ? a.name.localeCompare(b.name) : sort === "cpu" ? b.cpu - a.cpu : b.mem - a.mem));
  }, [groups, q, sort]);
  const maxMem = Math.max(1, ...groups.map((g) => g.mem));
  const nProcs = groups.reduce((a, g) => a + g.count, 0);
  const fr = useSettings().settings.language === "fr";
  const cpu = (v: number) => `${v < 0.05 ? "0" : fr ? v.toFixed(1).replace(".", ",") : v.toFixed(1)} %`;
  return (
    <Card flush title={t("Processus Windows")} sub={`${nProcs} ${t("Processus").toLowerCase()} · ${groups.length} ${t("applications")}`} icon={<Cpu size={16} />}
      right={
        <div className="row" style={{ gap: 8 }}>
          <div className="search"><Search size={14} /><input className="input" placeholder={t("Nom ou PID")} value={q} onChange={(e) => setQ(e.target.value)} /></div>
          <Seg value={sort} onChange={setSort} options={[["mem", "RAM"], ["cpu", "CPU"], ["name", t("Nom")]]} />
        </div>
      }>
      <table className="table" style={{ marginTop: 12 }}>
        <thead><tr><th>{t("Application")}</th><th className="num">{t("Processus")}</th><th className="num">CPU</th><th className="num">RAM</th></tr></thead>
        <tbody>
          {rows.map((g) => (
            <Fragment key={g.name}>
              <tr onClick={() => setOpen(open === g.name ? null : g.name)} style={{ cursor: "pointer" }}>
                <td><span className="row" style={{ gap: 6 }}><ChevronRight size={14} className={`chev ${open === g.name ? "open" : ""}`} /><span className="name">{g.name}</span></span></td>
                <td className="num">{g.count}</td>
                <td className="num muted">{cpu(g.cpu)}</td>
                <td className="num"><div className="cell-bar"><Meter thin total={maxMem} parts={[[g.mem, "m1"]]} />{bytes(g.mem)}</div></td>
              </tr>
              {open === g.name && g.procs.map((p) => (
                <tr key={p.pid} style={{ background: "var(--surface-2)" }}>
                  <td style={{ paddingLeft: 38 }}><span className="mono muted">PID {p.pid}</span><span className="muted"> · {t("lancé depuis")} {duration(p.secs)}</span></td>
                  <td />
                  <td className="num muted">{cpu(p.cpu)}</td>
                  <td className="num">{bytes(p.mem)}</td>
                </tr>
              ))}
            </Fragment>
          ))}
        </tbody>
      </table>
      {rows.length === 0 && <Empty icon={<Search size={24} />} title={t("Aucun processus ne correspond")} />}
    </Card>
  );
}

export default function Memory() {
  const t = useT();
  const snap = useSnap();
  const go = useNav();
  const vm = snap?.wsl.vm;
  const w = snap?.windows?.mem;
  const per = snap?.wsl.per_distro ?? [];
  const containers = (snap?.docker?.engines ?? []).flatMap((e) => e.containers ?? []).filter((c) => c.state === "running");
  const dockerMem = containers.reduce((a, c) => a + c.mem, 0);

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
        <div><h1>{t("Mémoire")}</h1><p>{w ? `${bytes(w.used)} ${t("utilisée sur")} ${bytes(w.total)}` : t("Collecte en cours…")}</p></div>
      </div>

      <div className="section-title"><Terminal size={15} />{t("WSL et Docker")}</div>
      {!snap?.wsl.installed ? (
        <Card><Empty icon={<ServerOff size={24} />} title={t("WSL n'est pas installé")} /></Card>
      ) : !vm ? (
        <Card><Empty icon={<ServerOff size={24} />} title={t("WSL ne tourne pas")}>{t("Aucune distribution n'est démarrée.")}</Empty></Card>
      ) : (
        <div className="stack">
          <div className="grid g4">
            <Stat label={t("VM WSL")} icon={<MemoryStick size={15} />} value={w?.vmmem} hint={w ? `${Math.round(pct(w.vmmem, w.total))} % ${t("de la RAM Windows")}` : "—"} />
            <Stat label={t("Programmes WSL")} icon={<Terminal size={15} />} value={vm.real} hint={t("mémoire réellement utilisée")} />
            <Stat label={t("Conteneurs Docker")} icon={<Container size={15} />} value={snap.docker ? dockerMem : undefined}
              hint={snap.docker ? `${containers.length} ${t("en cours")}` : t("Docker non détecté")} />
            <FreeRamTile />
          </div>

          <div className="grid g-2-1">
            <WslHistory />
            <Card title={t("Machine virtuelle WSL")} sub={bytes(vm.total)}>
              <Meter total={vm.total} parts={[[Math.max(0, vm.real - dockerMem), "m2"], [dockerMem, "m1"], [vm.cache, "m3"]]} label={t("Machine virtuelle WSL")} />
              <div className="legend" style={{ flexDirection: "column", gap: 8 }}>
                <span><i className="sw s2" />{t("Programmes WSL")}<b style={{ marginLeft: "auto" }}>{bytes(Math.max(0, vm.real - dockerMem))}</b></span>
                <span><i className="sw s1" />{t("Conteneurs Docker")}<b style={{ marginLeft: "auto" }}>{bytes(dockerMem)}</b></span>
                <span><i className="sw s3" />{t("Cache disque")}<b style={{ marginLeft: "auto" }}>{bytes(vm.cache)}</b></span>
                <span><i className="sw free" />{t("Libre")}<b style={{ marginLeft: "auto" }}>{bytes(vm.free)}</b></span>
                <span className="muted">{t("Swap utilisé")}<b style={{ marginLeft: "auto" }}>{bytes(vm.swap_used)} / {bytes(vm.swap_total)}</b></span>
              </div>
              <div className="card-head" style={{ marginTop: 18, marginBottom: 6 }}><h2>{t("Distributions")}</h2></div>
              <div className="row wrap" style={{ gap: 8 }}>
                {snap.wsl.distros.map((d) => (
                  <span key={d.name} className={`badge ${d.running ? "good run" : ""}`} style={{ padding: "5px 11px", fontSize: 12.5 }}>
                    {d.name} · {d.running ? t("Démarrée") : t("Arrêtée")}{d.version === 1 ? " · WSL1" : ""}
                  </span>
                ))}
              </div>
              {containers.length > 0 && (
                <>
                  <div className="card-head" style={{ marginTop: 18, marginBottom: 6 }}>
                    <h2>{t("Conteneurs les plus gourmands")}</h2>
                    <div className="right"><button className="btn ghost sm" onClick={() => go("docker")}>{t("Tout voir")}<ArrowRight size={14} /></button></div>
                  </div>
                  <div className="list">
                    {[...containers].sort((a, b) => b.mem - a.mem).slice(0, 5).map((c) => (
                      <div className="li" key={c.id} style={{ padding: "7px 2px" }}>
                        <span className="grow ellipsis name">{c.name}</span>
                        <Meter thin total={Math.max(1, ...containers.map((x) => x.mem))} parts={[[c.mem, "m1"]]} />
                        <span className="num" style={{ minWidth: 70, textAlign: "right" }}>{bytes(c.mem)}</span>
                      </div>
                    ))}
                  </div>
                </>
              )}
            </Card>
          </div>

          <Card title={t("Carte de la mémoire")}>
            <TreemapView root={tree} height={320} />
          </Card>
          {per.map((d) => <DistroCard key={d.name} d={d} />)}
        </div>
      )}

      <div className="section-title"><Monitor size={15} />{t("Windows")}</div>
      <div className="grid g4">
        <Stat label={t("RAM utilisée")} icon={<MemoryStick size={15} />} value={w?.used} hint={w ? `${Math.round(pct(w.used, w.total))} % ${t("utilisée sur")} ${bytes(w.total)}` : "—"} />
        <Stat label={t("RAM libre")} icon={<MemoryStick size={15} />} value={w?.available} hint={t("disponible immédiatement")} />
        <Stat label={t("En attente (standby)")} icon={<Archive size={15} />} value={w?.standby} hint={t("cache Windows, rendu à la demande")} />
        <Stat label={t("Compressée")} icon={<Archive size={15} />} value={w?.compressed} hint={t("mémoire compressée par Windows")} />
      </div>
      <div className="mt"><WindowsProcesses /></div>
    </div>
  );
}
