// File map: a nested treemap of a scanned folder. Each top-level folder is a colored group with
// a titled header; its files tile it edge to edge, in shades of the group's hue.
import { ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, ChevronRight, EyeOff, Folder, Loader2, RotateCcw } from "lucide-react";
import { bytes, TreeNode } from "./api";
import { useT } from "./i18n";
import { useSettings } from "./App";

// file type, for the tooltip only (color now follows the folder)
const TYPES: [label: string, exts: string][] = [
  ["Code et texte", "js mjs cjs ts tsx jsx py rs go c h cc cpp hpp cs java kt rb php html htm css scss less md txt yml yaml toml ini cfg conf xml sh ps1 psm1 bat cmd lua sql vue svelte map gradle"],
  ["Images", "png jpg jpeg gif bmp webp svg ico tif tiff psd raw heic avif exr hdr tga dds kra xcf"],
  ["Vidéo et audio", "mp4 mkv avi mov webm wmv flv m4v mp3 wav flac ogg m4a aac opus wma mid"],
  ["Archives et disques", "zip 7z rar tar gz tgz xz bz2 zst iso img vhd vhdx vmdk cab wim esd swm"],
  ["Programmes", "exe dll sys msi so a lib dylib node pdb o obj pyd pyc jar class wasm appx msix efi drv mui cat rlib rmeta rcgu ilk exp nupkg vsix apk"],
  ["Documents", "pdf doc docx xls xlsx ppt pptx odt ods odp epub rtf csv one"],
  ["Données", "db sqlite sqlite3 log dat bin pak json jsonl ldb blob cache idx pack journal mdb edb etl evtx pf bak tmp"],
];
const EXT = new Map<string, string>();
TYPES.forEach(([l, e]) => e.split(" ").filter(Boolean).forEach((x) => EXT.set(x, l)));

const isDir = (n: TreeNode) => !!n.children?.length || !!n.dir;
const isRest = (n: TreeNode) => n.path == null && n.name === "…";
const typeOf = (n: TreeNode) => {
  if (isRest(n)) return "Petits éléments regroupés";
  if (isDir(n)) return "Dossier";
  const i = n.name.lastIndexOf(".");
  return (i > 0 && EXT.get(n.name.slice(i + 1).toLowerCase())) || "Fichier";
};

// OKLCH hues of the dataviz categorical slots, in their fixed order (blue, orange, aqua, yellow, magenta, green, violet, red)
export const HUES = [255, 45, 175, 80, 350, 145, 290, 25];
const MAX_GROUPS = HUES.length;

type Box = { n: TreeNode; x: number; y: number; w: number; h: number; anc: TreeNode[]; g: number; level: number };
type Frame = Box & { head: number };

function worst(row: number[], sum: number, side: number) {
  let m = 0;
  for (const a of row) m = Math.max(m, (side * side * a) / (sum * sum), (sum * sum) / (side * side * a));
  return m;
}

/** Squarified treemap (Bruls et al.) of nodes into a rectangle. */
export function squarify(nodes: TreeNode[], x: number, y: number, w: number, h: number) {
  const out: { n: TreeNode; x: number; y: number; w: number; h: number }[] = [];
  const total = nodes.reduce((a, n) => a + n.size, 0);
  if (total <= 0 || w <= 0 || h <= 0) return out;
  const items = nodes.map((n) => ({ n, a: (n.size * w * h) / total }));
  let i = 0;
  while (i < items.length) {
    const side = Math.min(w, h);
    let row = [items[i].a], sum = items[i].a, j = i + 1;
    let wr = worst(row, sum, side);
    while (j < items.length) {
      const r2 = [...row, items[j].a], s2 = sum + items[j].a, w2 = worst(r2, s2, side);
      if (w2 > wr) break;
      row = r2; sum = s2; wr = w2; j++;
    }
    const thick = sum / side;
    let off = 0;
    for (let k = i; k < j; k++) {
      const len = items[k].a / thick;
      out.push(w >= h ? { n: items[k].n, x, y: y + off, w: thick, h: len } : { n: items[k].n, x: x + off, y, w: len, h: thick });
      off += len;
    }
    if (w >= h) { x += thick; w -= thick; } else { y += thick; h -= thick; }
    i = j;
  }
  return out;
}

const kids = (n: TreeNode) => (n.children ?? []).filter((c) => c.size > 0).sort((a, b) => b.size - a.size);

/** Color slot of each group: the children of the first folder that really branches (a folder
 *  holding 90 % of its parent is walked through, else everything would share one color). */
function groups(root: TreeNode) {
  let n = root;
  for (let k = kids(n); k[0]?.children?.length && k[0].size >= n.size * 0.9; k = kids(n)) n = k[0];
  const m = new Map<TreeNode, number>();
  let g = 0;
  for (const c of kids(n)) m.set(c, isRest(c) || g >= MAX_GROUPS ? -1 : g++);
  return m;
}

/** Names from below `from` down to `to`, or null when `to` is not in the tree. */
function namesTo(from: TreeNode, to: TreeNode): string[] | null {
  if (from === to) return [];
  for (const c of from.children ?? []) {
    const p = namesTo(c, to);
    if (p) return [c.name, ...p];
  }
  return null;
}
const walk = (root: TreeNode, names: string[]) =>
  names.reduce<TreeNode | undefined>((n, name) => n?.children?.find((c) => c.name === name), root);

/** Folders from below `from` down to `to` (inclusive), for the breadcrumb. */
function pathTo(from: TreeNode, to: TreeNode): TreeNode[] {
  for (const c of from.children ?? []) {
    if (c === to) return [c];
    const p = c.children ? pathTo(c, to) : [];
    if (p.length) return [c, ...p];
  }
  return [];
}

function layout(root: TreeNode, W: number, H: number, gmap: Map<TreeNode, number>, hidden: Set<TreeNode>) {
  const shown = (n: TreeNode) => kids(n).filter((c) => !hidden.has(c));
  const boxes: Box[] = [];
  const frames: Frame[] = [];
  const rec = (n: TreeNode, x: number, y: number, w: number, h: number, anc: TreeNode[], g: number, level: number) => {
    if (w < 1 || h < 1) return;
    g = gmap.get(n) ?? g;
    if (n.children?.length && w > 8 && h > 8) {
      // titled header on the two first levels when there is room for the name
      const head = level === 0 ? (w > 70 && h > 50 ? 24 : 0) : level === 1 ? (w > 90 && h > 46 ? 18 : 0) : 0;
      frames.push({ n, x, y, w, h, anc, g, level, head });
      const pad = level === 1 && head ? 1 : 0; // hairline frame around titled sub-folders
      for (const p of squarify(shown(n), x + pad, y + head, w - 2 * pad, h - head - pad)) rec(p.n, p.x, p.y, p.w, p.h, [...anc, n], g, level + 1);
    } else boxes.push({ n, x, y, w, h, anc, g, level });
  };
  const GAP = 3; // only between top-level groups
  for (const p of squarify(shown(root), 0, 0, W, H)) {
    rec(p.n, p.x + GAP / 2, p.y + GAP / 2, p.w - GAP, p.h - GAP, [], -1, 0);
  }
  return { boxes, frames };
}

// stable small variation per name, so neighbouring files read apart without gaps
const jitter = (s: string) => {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return ((h >>> 0) % 1000) / 1000 - 0.5;
};

function useDark() {
  const get = () => {
    const t = document.documentElement.dataset.theme;
    return t ? t === "dark" : matchMedia("(prefers-color-scheme: dark)").matches;
  };
  const [dark, setDark] = useState(get);
  useEffect(() => {
    const bump = () => setDark(get());
    const mo = new MutationObserver(bump);
    mo.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    const mq = matchMedia("(prefers-color-scheme: dark)");
    mq.addEventListener("change", bump);
    return () => { mo.disconnect(); mq.removeEventListener("change", bump); };
  }, []);
  return dark;
}

/** Colors of a group: header, file shades. Gray groups keep a hint of chroma. */
function palette(g: number, dark: boolean) {
  const h = g < 0 ? 260 : HUES[g];
  const c = g < 0 ? 0.012 : 0.12;
  return {
    head: `oklch(${dark ? 0.38 : 0.5} ${c * 0.9} ${h})`,
    frame: `oklch(${dark ? 0.3 : 0.42} ${c * 0.8} ${h})`,
    file: (name: string, level: number) => `oklch(${(dark ? 0.6 : 0.7) + jitter(name) * 0.1 - Math.min(level, 4) * 0.025} ${c} ${h})`,
  };
}

const swatch = (g: number) => ({ background: `oklch(0.62 ${g < 0 ? 0.012 : 0.12} ${g < 0 ? 260 : HUES[g]})` });

export function FileMap({ root, height = 540, onExpand, actions, kindOf, help, fmt = bytes }: {
  /** A new root with the same names (live data) keeps the current folder, selection and hidden items. */
  root: TreeNode;
  /** Formats the sizes, bytes by default. */
  fmt?: (n: number) => string;
  /** Type shown in the tooltip (default: file type from the extension). */
  kindOf?: (n: TreeNode) => string;
  /** Hint shown when nothing is selected. */
  help?: string;
  height?: number;
  /** Loads the content of a folder the stored scan merged into one block. */
  onExpand?: (n: TreeNode) => Promise<TreeNode | null>;
  /** Buttons shown for the selected item. */
  actions?: (n: TreeNode) => ReactNode;
}) {
  const t = useT();
  const fr = useSettings().settings.language === "fr";
  const wrap = useRef<HTMLDivElement>(null);
  const cv = useRef<HTMLCanvasElement>(null);
  const [W, setW] = useState(0);
  const [trail, setTrail] = useState<TreeNode[]>([root]);
  const [hover, setHover] = useState<{ b: Box; mx: number; my: number } | null>(null);
  const [selN, setSelN] = useState<TreeNode | null>(null);
  const [loading, setLoading] = useState(false);
  const [rev, setRev] = useState(0); // bumps when a folder gets expanded in place
  const [hidden, setHidden] = useState<Set<TreeNode>>(new Set()); // right-clicked out of the map
  const dark = useDark();
  if (trail[0] !== root) {
    const old = trail[0];
    const move = (n: TreeNode) => { const p = namesTo(old, n); return p ? walk(root, p) : undefined; };
    const next = [root];
    for (const n of trail.slice(1)) { const m = move(n); if (!m) break; next.push(m); }
    setTrail(next);
    setSelN(selN ? move(selN) ?? null : null);
    setHidden(new Set([...hidden].map(move).filter((n): n is TreeNode => !!n)));
  }
  const cur = trail[trail.length - 1] ?? root;

  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setW(Math.floor(e.contentRect.width)));
    if (wrap.current) ro.observe(wrap.current);
    return () => ro.disconnect();
  }, []);

  const gmap = useMemo(() => groups(cur), [cur, rev]);
  const { boxes, frames } = useMemo(() => (W ? layout(cur, W, height, gmap, hidden) : { boxes: [], frames: [] }), [cur, W, height, gmap, hidden]);
  const sel = selN ? frames.find((b) => b.n === selN) ?? boxes.find((b) => b.n === selN) ?? null : null;
  const setSel = (b: Box | null) => setSelN(b?.n ?? null);
  const kind = (n: TreeNode) => (kindOf ? kindOf(n) : t(typeOf(n)));

  useEffect(() => {
    const c = cv.current;
    if (!c || !W) return;
    const dpr = window.devicePixelRatio || 1;
    c.width = W * dpr; c.height = height * dpr;
    c.style.width = `${W}px`; c.style.height = `${height}px`;
    const g = c.getContext("2d")!;
    g.setTransform(dpr, 0, 0, dpr, 0, 0);
    g.clearRect(0, 0, W, height);
    const font = getComputedStyle(c).fontFamily;
    const fit = (s: string, max: number) => {
      if (g.measureText(s).width <= max) return s;
      let lo = 0, hi = s.length;
      while (lo < hi) { const m = (lo + hi + 1) >> 1; if (g.measureText(s.slice(0, m) + "…").width <= max) lo = m; else hi = m - 1; }
      return lo > 1 ? s.slice(0, lo) + "…" : "";
    };
    const tops = frames.filter((f) => f.level === 0);
    const topLeaves = boxes.filter((b) => b.level === 0);
    // each top-level group: rounded, clipped, filled with its frame color
    for (const f of [...tops, ...topLeaves]) {
      g.save();
      g.beginPath(); g.roundRect(f.x, f.y, f.w, f.h, 7); g.clip();
      g.fillStyle = palette(f.g, dark).frame;
      g.fillRect(f.x, f.y, f.w, f.h);
      const inside = (b: Box) => b === f || b.anc[0] === f.n;
      for (const b of boxes) if (inside(b)) {
        const p = palette(b.g, dark);
        g.fillStyle = p.file(b.n.name, b.level);
        g.fillRect(b.x, b.y, b.w, b.h);
        g.strokeStyle = dark ? "rgba(0,0,0,.28)" : "rgba(255,255,255,.35)";
        g.lineWidth = 1;
        if (b.w > 3 && b.h > 3) g.strokeRect(b.x + 0.5, b.y + 0.5, b.w - 1, b.h - 1);
        if (isRest(b.n) || (!b.n.children?.length && b.n.dir)) { // merged or not detailed: subtle stripes
          g.save(); g.beginPath(); g.rect(b.x, b.y, b.w, b.h); g.clip();
          g.strokeStyle = "rgba(255,255,255,.14)";
          for (let d = -b.h; d < b.w; d += 6) { g.beginPath(); g.moveTo(b.x + d, b.y + b.h); g.lineTo(b.x + d + b.h, b.y); g.stroke(); }
          g.restore();
        }
        if (b.w > 64 && b.h > 30) {
          g.fillStyle = "rgba(255,255,255,.96)";
          g.font = `600 12px ${font}`;
          g.fillText(fit(b.n.name, b.w - 14), b.x + 7, b.y + 17);
          if (b.h > 44) {
            g.fillStyle = "rgba(255,255,255,.75)";
            g.font = `500 11px ${font}`;
            g.fillText(fit(fmt(b.n.size), b.w - 14), b.x + 7, b.y + 32);
          }
        }
      }
      // titled headers of this group (the group itself and its sub-folders)
      for (const fr2 of frames) if (fr2.head && (fr2 === f || fr2.anc[0] === f.n)) {
        const p = palette(fr2.g, dark);
        g.fillStyle = fr2.level === 0 ? p.head : p.frame;
        g.fillRect(fr2.x, fr2.y, fr2.w, fr2.head);
        const size = fmt(fr2.n.size);
        g.font = `500 ${fr2.level === 0 ? 11.5 : 10.5}px ${font}`;
        const sw = g.measureText(size).width;
        g.fillStyle = "rgba(255,255,255,.7)";
        if (fr2.w > sw + 60) g.fillText(size, fr2.x + fr2.w - sw - 8, fr2.y + fr2.head - (fr2.level === 0 ? 8 : 5));
        g.fillStyle = "#fff";
        g.font = `${fr2.level === 0 ? 650 : 600} ${fr2.level === 0 ? 12.5 : 11}px ${font}`;
        g.fillText(fit(fr2.n.name, fr2.w - (fr2.w > sw + 60 ? sw + 24 : 14)), fr2.x + 8, fr2.y + fr2.head - (fr2.level === 0 ? 8 : 5));
      }
      g.restore();
    }
  }, [boxes, frames, W, height, dark]);

  const hit = (e: React.MouseEvent): { b: Box; mx: number; my: number } | null => {
    const r = cv.current!.getBoundingClientRect();
    const mx = e.clientX - r.left, my = e.clientY - r.top;
    for (const f of frames) if (f.head && mx >= f.x && mx < f.x + f.w && my >= f.y && my < f.y + f.head) return { b: f, mx, my };
    for (let i = boxes.length - 1; i >= 0; i--) {
      const b = boxes[i];
      if (mx >= b.x && mx < b.x + b.w && my >= b.y && my < b.y + b.h) return { b, mx, my };
    }
    return null;
  };

  const zoom = async (n: TreeNode, from?: Box | null) => {
    setSel(null); setHover(null);
    if (!n.children?.length && n.dir && onExpand) {
      setLoading(true);
      try {
        const r = await onExpand(n);
        if (r?.children?.length) { n.children = r.children; setRev((x) => x + 1); }
      } finally { setLoading(false); }
    }
    if (!n.children?.length) return;
    // walk from the current folder down to n so the breadcrumb shows every level
    const list = from ? [...from.anc, from.n] : pathTo(cur, n);
    setTrail([...trail, ...(list.includes(n) ? list.slice(0, list.indexOf(n) + 1) : [n])]);
  };
  const toggle = (n: TreeNode) => {
    const h = new Set(hidden);
    if (h.has(n)) h.delete(n); else h.add(n);
    setHidden(h); setHover(null);
    if (selN === n) setSelN(null);
  };
  const up = () => { if (trail.length > 1) { setTrail(trail.slice(0, -1)); setSel(null); } };

  const name = (n: TreeNode) => (isRest(n) ? t("Autres éléments") : n.name);
  const share = (n: TreeNode) => (cur.size ? ` · ${((n.size / cur.size) * 100).toLocaleString(fr ? "fr-FR" : "en-US", { maximumFractionDigits: 1 })} %` : "");
  const legend = [...gmap].filter(([n]) => n.size > 0);
  const hiddenOther = [...hidden].filter((n) => !gmap.has(n));
  const hiddenSize = [...hidden].reduce((a, n) => a + n.size, 0);

  return (
    <div className="fmap-wrap">
      <div className="fmap-bar">
        <button className="btn sm icon" disabled={trail.length < 2} onClick={up} title={t("Dossier parent")}><ArrowUp size={14} /></button>
        <div className="fmap-crumbs">
          {trail.map((n, i) => (
            <span key={i} className="row" style={{ gap: 2 }}>
              {i > 0 && <ChevronRight size={13} className="muted" />}
              {i < trail.length - 1 ? <button onClick={() => { setTrail(trail.slice(0, i + 1)); setSel(null); }}>{n.name}</button> : <b>{n.name}</b>}
            </span>
          ))}
        </div>
        <span className="fmap-total">{hiddenSize ? <><small>{t("affiché")}</small>{fmt(Math.max(0, cur.size - hiddenSize))}<small>/ {fmt(cur.size)}</small></> : fmt(cur.size)}</span>
      </div>
      <div ref={wrap} className="fmap" style={{ height }} onMouseLeave={() => setHover(null)}>
        <canvas ref={cv}
          onMouseMove={(e) => setHover(hit(e))}
          onClick={(e) => setSel(hit(e)?.b ?? null)}
          onDoubleClick={(e) => { const h = hit(e); if (!h) return; const n = h.b.anc[0] ?? h.b.n; if (isDir(n)) zoom(n, h.b); }}
          onContextMenu={(e) => { e.preventDefault(); const h = hit(e); if (h) toggle(h.b.n); }} />
        {sel && <div className="sel" style={{ left: sel.x, top: sel.y, width: sel.w, height: sel.h }} />}
        {hover && (
          <>
            <div className="hl" style={{ left: hover.b.x, top: hover.b.y, width: hover.b.w, height: hover.b.h }} />
            <div className="tip" style={{ left: Math.max(4, Math.min(hover.mx + 14, W - 392)), top: hover.my + 16 > height - 90 ? hover.my - 90 : hover.my + 16 }}>
              <div className="r" style={{ marginTop: 0 }}><span className="sw" style={swatch(hover.b.g)} /><b className="ellipsis">{name(hover.b.n)}</b></div>
              <div className="r">{fmt(hover.b.n.size)}{share(hover.b.n)} · {kind(hover.b.n)}</div>
              {hover.b.n.path && <div className="p">{hover.b.n.path}</div>}
            </div>
          </>
        )}
        {loading && <div className="loading"><Loader2 size={22} className="spin" /></div>}
      </div>
      <div className="fmap-info">
        {sel ? (
          <>
            <span className="ic" style={swatch(sel.g)} />
            <div className="txt">
              <div className="ellipsis"><b>{name(sel.n)}</b> <span className="muted">{fmt(sel.n.size)}{share(sel.n)} · {kind(sel.n)}</span></div>
              <div className="p ellipsis" title={sel.n.path ?? ""}>{sel.n.path}</div>
            </div>
            {isDir(sel.n) && <button className="btn sm" onClick={() => zoom(sel.n, sel)}><Folder size={13} />{t("Ouvrir")}</button>}
            <button className="btn sm ghost" onClick={() => toggle(sel.n)}><EyeOff size={13} />{t("Masquer")}</button>
            {actions?.(sel.n)}
          </>
        ) : (
          <span className="muted">{help ?? t("Survolez pour voir un fichier, cliquez pour le sélectionner, double-cliquez pour entrer dans un dossier, clic droit pour le masquer de la carte.")}</span>
        )}
      </div>
      <div className="fmap-legend">
        {legend.map(([n, gi]) => (
          <button key={n.path ?? n.name} className={`chip ${hidden.has(n) ? "off" : ""}`} title={t("Clic droit : masquer ou réafficher")}
            onClick={() => (hidden.has(n) ? toggle(n) : isDir(n) && zoom(n))} onContextMenu={(e) => { e.preventDefault(); toggle(n); }}>
            <i className="sw" style={swatch(gi)} />{name(n)}<b>{fmt(n.size)}</b>
          </button>
        ))}
        {hiddenOther.map((n) => (
          <button key={n.path ?? n.name} className="chip off" title={n.path ?? ""} onClick={() => toggle(n)}>
            <EyeOff size={12} />{name(n)}<b>{fmt(n.size)}</b>
          </button>
        ))}
        {hidden.size > 0 && <button className="chip" onClick={() => setHidden(new Set())}><RotateCcw size={12} />{t("Tout réafficher")}</button>}
      </div>
    </div>
  );
}
