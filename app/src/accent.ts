import type { CSSProperties } from "react";
import type { Look } from "./api";
import { HUES } from "./filemap";

export type Accent = Look["accent"];

/** Behind the cards: grey, tinted with the main colour, or pure black (white in the light theme). */
type Backdrop = Look["backdrop"];
export type Style = Look & { name: string };
const style = (name: string, a: string, b: string, backdrop: Backdrop = "neutral"): Style => ({ name, accent: [a, b], backdrop });

/** Main colour, then second colour of the gradients. Groups of 6: the grid has 3 or 2 columns. */
export const STYLES: [string, Style[]][] = [
  ["Rouges", [
    style("Rubis", "#ff2442", "#ff7a59", "tint"),
    style("Rouge intense", "#ff1f35", "#ff5c7a", "contrast"),
    style("Lave", "#ff3d1f", "#ffb020", "tint"),
    style("Cerise", "#f5124f", "#ff5fa8"),
    style("Néon", "#ff2350", "#8b5cf6", "contrast"),
    style("Feu et glace", "#ff2e43", "#22d3ee"),
  ]],
  ["Ambiances", [
    style("Aurore", "#a855f7", "#fb7185", "tint"),
    style("Océan", "#2f7bff", "#2dd4bf", "tint"),
    style("Forêt", "#22b573", "#b5d33d", "tint"),
    style("Or", "#f5b301", "#ff7a1a", "contrast"),
    style("Cyber", "#22d3ee", "#f043c4", "contrast"),
    style("Graphite", "#64748b", "#94a3b8", "tint"),
  ]],
  ["Classiques", [
    style("Violet", "#7c5cff", "#22d3ee"),
    style("Bleu", "#3b82f6", "#22d3ee"),
    style("Turquoise", "#06b6d4", "#6366f1"),
    style("Vert", "#10b981", "#22d3ee"),
    style("Rose", "#ec4899", "#a855f7"),
    style("Orange", "#f97316", "#a855f7"),
  ]],
];
/** Colours the series were drawn for: they turn with the main colour from there. */
const ORIGIN = "#7c5cff";

/** OKLCH hue of a #rrggbb colour, in degrees. */
export function hue(hex: string) {
  const [r, g, b] = [1, 3, 5].map((i) => { const v = parseInt(hex.slice(i, i + 2), 16) / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; });
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b), m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b), s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const h = Math.atan2(0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s, 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s) * (180 / Math.PI);
  return (h + 360) % 360;
}
const gap = (a: number, b: number) => { const d = Math.abs(a - b) % 360; return Math.min(d, 360 - d); };

/** Hues of processor, memory and graphics card on one chart: always far enough apart to be told from each other. */
export function chartHues([a, b]: Accent): [number, number, number] {
  const h1 = hue(a), h2 = gap(h1, hue(b)) < 35 ? (h1 + 290) % 360 : hue(b);
  const h3 = [345, 255, 300, 210].reduce((x, y) => (Math.min(gap(y, h1), gap(y, h2)) > Math.min(gap(x, h1), gap(x, h2)) ? y : x));
  return [h1, h2, h3];
}

const BASE = [...HUES];

/** Variables everything else derives from in styles.css: on the page, or on a preview (.style-prev). */
export function styleVars(a: Accent): Record<string, string> {
  const [h1, h2] = a.map(hue), mid = (h1 + (((h2 - h1 + 540) % 360) - 180) / 2 + 360) % 360;
  const v: Record<string, string> = { "--a1": a[0], "--a2": a[1], "--turn": String(h1 - hue(ORIGIN)) }; // series and programs turn together, so they stay as distinct as before
  chartHues(a).forEach((h, i) => { v[`--h${i + 1}`] = String(h); });
  v["--tile-h"] = gap(mid, 27) < 35 ? "355" : String(mid); // red means "80 % and more": a plain tile goes to raspberry
  return v;
}

/** Colours the whole app. */
export function applyStyle({ accent, backdrop }: Look) {
  const root = document.documentElement, vars = styleVars(accent);
  Object.entries(vars).forEach(([k, v]) => root.style.setProperty(k, v));
  root.dataset.backdrop = backdrop;
  BASE.forEach((h, i) => { HUES[i] = (h + Number(vars["--turn"]) + 360) % 360; });
}

/** Look of a ready-made style, by name. */
export const look = (name: string): Look => { const { accent, backdrop } = STYLES.flatMap((g) => g[1]).find((s) => s.name === name)!; return { accent, backdrop }; };
/** Props of a block drawn in its own style: everything in it follows (see .styled in styles.css). */
export const styled = (l: Look | null | undefined, className = "") => (l ? { className: `${className} styled`, "data-backdrop": l.backdrop, style: styleVars(l.accent) as CSSProperties } : { className });
