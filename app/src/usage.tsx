// Who uses a chip (processor, graphics card): chart bands, "everything else", map and mini charts.
import { ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { History, ListTree } from "lucide-react";
import { decimal, percent, TreeNode } from "./api";
import { useSnap } from "./App";
import { AppLogo, useApps } from "./applist";
import { FileMap, HUES } from "./filemap";
import { useT } from "./i18n";
import { Serie, Spark } from "./memchart";
import { Card, Empty, Meter } from "./ui";
import { useMemActions } from "./pages/Memory";

/** Use of each program ("source:name") at one moment. */
type Used = { procs: Record<string, number> };

/** Columns that fill every row (20 → 5 × 4, 16 → 4 × 4, 12 → 4 × 3), a bit wider than tall, `max` that fit. */
function coreCols(n: number, max: number) {
  let best = 1, score = Infinity;
  for (let c = n > 4 ? Math.min(3, max) : 1; c <= Math.min(n, max); c++) {
    const rows = Math.ceil(n / c), s = (rows * c - n) * 10 + Math.abs(c / rows - 1.5);
    if (s < score) { best = c; score = s; }
  }
  return best;
}

/** Mini charts in % that fill whole rows: the cores, the engines of a graphics card. `row`: on one line when they fit. */
export function MiniGrid({ title, icon, sub, items, ts, picked, row }: { row?: boolean; title: string; icon: ReactNode; sub: string; items: { name: string; value: number; values: number[]; /** instead of the % */ text?: string }[]; ts: number[]; picked?: number }) {
  const t = useT();
  const box = useRef<HTMLDivElement>(null);
  const [w, setW] = useState(1200);
  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setW(e.contentRect.width));
    if (box.current) ro.observe(box.current);
    return () => ro.disconnect();
  }, []);
  return (
    <Card title={title} sub={sub} icon={icon}>
      <div className="cores" ref={box} style={{ gridTemplateColumns: `repeat(${row && items.length * 140 <= w ? items.length : coreCols(items.length, Math.max(2, Math.floor(w / 140)))}, minmax(0, 1fr))` }}>
        {items.map((x) => (
          <div key={x.name} className="core"><span>{x.name}<b>{x.text ?? `${Math.round(x.value)} %`}</b></span><Spark ts={ts} values={x.values} max={100} mark={picked} label={x.name} /></div>
        ))}
      </div>
      {!items.length && <div className="muted">{t("Pas de détail pour cet instant")}</div>}
    </Card>
  );
}

/** Display name of a "source:name" key. */
export function useNameOf() {
  const t = useT();
  const { info } = useApps();
  return (k: string) => {
    const s = k.slice(k.indexOf(":") + 1);
    if (k[0] === "k") return t("Cache WSL (récupérable)");
    if (k[0] === "s") return t(s === "kernel" ? "Noyau et pilotes" : "Partagée entre programmes");
    return k[0] === "w" ? info(s)?.name ?? s : `${t(s.slice(s.indexOf(":") + 1))} · ${s.slice(0, s.indexOf(":"))}`;
  };
}

/** Average of each program over these points, busiest first. */
export function average(points: Used[]) {
  const sum = new Map<string, number>();
  for (const p of points) for (const [k, v] of Object.entries(p.procs)) sum.set(k, (sum.get(k) ?? 0) + v / points.length);
  return [...sum].filter(([k]) => !/^w:vmmem/i.test(k)).sort((a, b) => b[1] - a[1]);
}

// what the least obvious Windows processes do
const WHAT: Record<string, string> = {
  system: "et ses pilotes", "system interrupts": "réseau, disque, son, USB…", csrss: "sessions et consoles Windows", explorer: "bureau et barre des tâches", wmiprvse: "mesures demandées par d'autres apps",
  registry: "registre", services: "services de Windows", lsass: "connexion et mots de passe", searchindexer: "indexation de la recherche", vmwp: "machine virtuelle WSL",
};

/** What the "everything else" band of the chart is made of. */
export function RestDialog({ list, note, leftNote, total, when, nameOf, onClose, fmt = percent }: { list: [string, number][]; /** what the programs listed have in common */ note: string; /** what the part without a program is */ leftNote: string; total: number; when: string; fmt?: (v: number) => string; nameOf: (k: string) => string; onClose: () => void }) {
  const t = useT();
  const { info } = useApps();
  useEffect(() => {
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  }, [onClose]);
  const least = fmt === percent ? 0.01 : 2 ** 20;
  const shown = list.filter(([, v]) => v >= least);
  const left = total - shown.reduce((a, [, v]) => a + v, 0);
  const max = Math.max(0.01, shown[0]?.[1] ?? 0);
  const fine = (v: number) => (fmt === percent && v < 0.1 ? "< 0,1 %".replace(",", decimal(0.1).includes(",") ? "," : ".") : fmt(v));
  return createPortal(
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal" role="dialog" aria-modal="true" aria-label={t("Tout le reste")} style={{ width: "min(640px, calc(100vw - 40px))" }}>
        <h3><ListTree size={18} />{t("Tout le reste")} · {fmt(total)}</h3>
        <div className="modal-body">{note} · {when}</div>
        <div className="list steps">
          {shown.map(([k, v]) => {
            const id = k.slice(2), what = k[0] === "w" && WHAT[id.toLowerCase()];
            return (
              <div className="li" key={k}>
                <AppLogo small name={nameOf(k)} icon={k[0] === "w" ? info(id)?.icon : undefined} />
                <span className="grow">{nameOf(k)}{what && <small className="muted">{t(what)}</small>}</span>
                <Meter thin total={max} parts={[[v, "m1"]]} /><b className="num" style={{ width: 64, textAlign: "right" }}>{fine(v)}</b>
              </div>
            );
          })}
          {left >= 10 * least && <div className="li"><span className="grow">{t("Non attribué")}<small className="muted">{leftNote}</small></span><b>{fmt(left)}</b></div>}
        </div>
        <div className="foot"><button className="btn primary" autoFocus onClick={onClose}>{t("Fermer")}</button></div>
      </div>
    </div>, document.body);
}

type UseNode = TreeNode & { act?: { name: string; protected: boolean }; children?: UseNode[] };

/** Same map as the memory, sized by the use of a chip. `root`: its name, `small`: programs under it are merged, `unit`: what a block is a share of. */
export function UseMap({ list, title, sub, root, unit, small: least = 0.05, fmt = percent, past, live, nameOf }: { list: [string, number][]; title: string; sub: (total: number) => string; root: string; unit: string; small?: number; fmt?: (v: number) => string; past: boolean; live: boolean; nameOf: (k: string) => string }) {
  const t = useT();
  const groups = useSnap()?.windows?.groups;
  const action = useMemActions();
  const tree = useMemo((): UseNode => {
    const total = (c: UseNode[]) => c.reduce((a, n) => a + n.size, 0);
    const group = (name: string, l: UseNode[]): UseNode[] => {
      const small = l.filter((n) => n.size < least);
      const kids = small.length > 1 ? [...l.filter((n) => n.size >= least), { name: "…", path: null, size: total(small) }] : l;
      return l.length ? [{ name, path: null, size: total(l), children: kids }] : [];
    };
    const win = new Map((groups ?? []).map((g) => [g.name, g]));
    const of = (f: (k: string) => boolean) => list.filter(([k]) => f(k)).map(([k, size]): UseNode => ({ name: k[0] === "l" ? nameOf(k).split(" · ")[0] : nameOf(k), path: null, size, act: live && k[0] === "w" && win.has(k.slice(2)) ? win.get(k.slice(2)) : undefined }));
    const sys = (k: string) => k[0] === "w" && (win.get(k.slice(2))?.protected ?? false);
    const distros = [...new Set(list.filter(([k]) => k[0] === "l").map(([k]) => k.split(":")[1]))];
    const kids = [
      ...group(t("Apps Windows"), of((k) => k[0] === "w" && !sys(k))), ...group(t("Système Windows"), of(sys)),
      ...group("WSL", distros.flatMap((d) => group(d, of((k) => k.startsWith(`l:${d}:`))))), ...group(t("Conteneurs Docker"), of((k) => k[0] === "c")),
    ];
    return { name: root, path: null, size: total(kids), children: kids };
  }, [list, live, root, t]);
  return (
    <Card title={title} sub={sub(tree.size)} icon={past ? <History size={16} /> : undefined}>
      {tree.size > 0 ? (
        <FileMap root={tree} height={420} fmt={fmt}
          kindOf={(n) => (n.name === "…" ? t("Petites applications regroupées") : n.children?.length ? t("Groupe") : unit)}
          help={t("Survolez un bloc pour le détail, cliquez pour le sélectionner et agir, double-cliquez pour entrer dans un groupe, clic droit pour le masquer.")}
          actions={(n) => { const a = (n as UseNode).act; return a && action({ k: "win", name: a.name, protected: a.protected }); }} />
      ) : list.length || past ? <Empty icon={<ListTree size={24} />} title={t("Rien à afficher pour cet instant")} /> : <div className="skeleton" style={{ height: 300 }} />}
    </Card>
  );
}

// a program keeps its colour while it is drawn, even when the ranking changes
const slots = new Map<string, number>();
const SHADES = [0.66, 0.5, 0.82]; // same hues again, darker then lighter, past 8 programs
export const color = (slot: number) => `oklch(${SHADES[Math.floor(slot / HUES.length) % SHADES.length]} 0.15 ${HUES[slot % HUES.length]})`;

/** Programs to name, each with the points where it reaches `min`, and `edge`: the ones next to them. */
export function bandsOf<T extends Used>(points: T[], shown: (k: string) => boolean, min: number) {
  const at = new Map<string, { on: Set<T>; edge: Set<T> }>();
  points.forEach((p, i) => {
    for (const [k, v] of Object.entries(p.procs)) {
      if (v < min || !shown(k) || /^w:vmmem/i.test(k)) continue;
      const b = at.get(k) ?? { on: new Set(), edge: new Set() };
      at.set(k, b);
      b.on.add(p);
      for (const q of points.slice(Math.max(0, i - 1), i + 2)) b.edge.add(q);
    }
  });
  for (const k of slots.keys()) if (!at.has(k)) slots.delete(k);
  for (const k of at.keys()) if (!slots.has(k)) {
    const used = new Set(slots.values());
    let i = 0;
    while (used.has(i)) i++;
    slots.set(k, i);
  }
  // the biggest over the period ends up on top of the stack
  const used = (b: { key: string; on: Set<T> }) => [...b.on].reduce((a, p) => a + p.procs[b.key], 0);
  return [...at].map(([key, b]) => ({ key, ...b, slot: slots.get(key)!, used: used({ key, on: b.on }) })).sort((a, b) => a.used - b.used);
}

/** Bands of the big chart, "everything else" first = at the bottom of the stack. `at`: the point behind a chart point. */
export function bandSeries<P, T extends Used & { total: number }>(bands: ReturnType<typeof bandsOf<T>>, at: (p: P) => T, rest: string, nameOf: (k: string) => string): Serie<P>[] {
  return [
    { key: "rest", name: rest, color: "var(--text-3)", get: (q) => { const p = at(q); return Math.max(1e-6, p.total - bands.reduce((a, x) => a + (x.on.has(p) ? p.procs[x.key] ?? 0 : 0), 0)); } },
    // not quite 0 next to a peak, so the band closes smoothly: the chart draws nothing for 0
    ...bands.map(({ key, on, edge, slot }): Serie<P> => ({ key: `p${slot}`, name: nameOf(key), color: color(slot), get: (q) => { const p = at(q); return on.has(p) ? p.procs[key] : edge.has(p) ? 1e-6 : 0; } })),
  ];
}

/** These points without the programs that have their own band at that moment. */
export const unnamed = <T extends Used>(points: T[], bands: ReturnType<typeof bandsOf<T>>) =>
  points.map((p) => ({ procs: Object.fromEntries(Object.entries(p.procs).filter(([k]) => !bands.some((x) => x.key === k && x.on.has(p)))) }));
