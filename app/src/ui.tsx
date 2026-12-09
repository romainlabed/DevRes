import { createContext, ReactNode, useCallback, useContext, useEffect, useRef, useState } from "react";
import { AlertTriangle, ArrowRight, Check, CheckCircle2, ChevronDown, ChevronRight, Loader2, Minus, Plus, RotateCcw, Wand2, XCircle } from "lucide-react";
import { ResponsiveContainer, Treemap as RTreemap } from "recharts";
import { bytes, bytesParts, TreeNode } from "./api";
import { useT } from "./i18n";

export function Card({ title, sub, icon, right, children, flush, className = "" }: {
  title?: ReactNode; sub?: ReactNode; icon?: ReactNode; right?: ReactNode; children?: ReactNode; flush?: boolean; className?: string;
}) {
  return (
    <section className={`card ${flush ? "flush" : ""} ${className}`}>
      {(title || right) && (
        <div className="card-head">
          {icon && <div className="icon-chip">{icon}</div>}
          <div>
            {title && <h2>{title}</h2>}
            {sub && <div className="sub">{sub}</div>}
          </div>
          {right && <div className="right">{right}</div>}
        </div>
      )}
      {children}
    </section>
  );
}

export function Stat({ label, value, hint, icon, hero, onClick, disabled }: {
  label: ReactNode; value: number | null | undefined; hint?: ReactNode; icon?: ReactNode; hero?: boolean; onClick?: () => void; disabled?: boolean;
}) {
  const [v, u] = bytesParts(value);
  const body = (
    <>
      <div className="label">{icon}{label}{onClick && <ArrowRight size={15} className="go" />}</div>
      <div className="value">{v}<small>{u}</small></div>
      {hint && <div className="hint">{hint}</div>}
    </>
  );
  const cls = `card stat ${hero ? "hero" : ""}`;
  return onClick ? <button type="button" className={`${cls} clickable`} onClick={onClick} disabled={disabled}>{body}</button> : <div className={cls}>{body}</div>;
}

/** Segmented bar: segments are [value, className]; total is the full width. */
export function Meter({ parts, total, thin, label }: { parts: [number, string][]; total: number; thin?: boolean; label?: string }) {
  return (
    <div className={`meter ${thin ? "thin" : ""}`} role="img" aria-label={label}>
      {parts.map(([v, c], i) => (
        <div key={i} className={c} style={{ width: `${total > 0 ? Math.max(0, (v / total) * 100) : 0}%` }} />
      ))}
    </div>
  );
}

export function Switch({ checked, onChange, label }: { checked: boolean; onChange: (v: boolean) => void; label?: string }) {
  return (
    <label className="switch" aria-label={label}>
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} />
      <span />
    </label>
  );
}

export function Seg<T extends string>({ value, options, onChange }: { value: T; options: [T, ReactNode][]; onChange: (v: T) => void }) {
  return (
    <div className="seg" role="radiogroup">
      {options.map(([v, l]) => (
        <button key={v} role="radio" aria-checked={v === value} className={v === value ? "on" : ""} onClick={() => onChange(v)}>{l}</button>
      ))}
    </div>
  );
}

export function Empty({ icon, title, children }: { icon: ReactNode; title: ReactNode; children?: ReactNode }) {
  return (
    <div className="empty">
      <div className="big">{icon}</div>
      <b>{title}</b>
      {children}
    </div>
  );
}

export function Setting({ title, desc, children }: { title: ReactNode; desc?: ReactNode; children: ReactNode }) {
  return (
    <div className="setting">
      <div className="txt"><b>{title}</b>{desc && <small>{desc}</small>}</div>
      {children}
    </div>
  );
}

// ---------- confirm + toasts + action runner ----------

/** ack: a checkbox the user must tick before the confirm button works (serious warnings). */
type ConfirmOpts = { title: string; body?: ReactNode; steps?: ReactNode[]; danger?: boolean; confirm?: string; ack?: string };
type Toast = { id: number; ok: boolean; text: string };
type Ctx = { confirm: (o: ConfirmOpts) => Promise<boolean>; toast: (ok: boolean, text: string) => void };
const UiCtx = createContext<Ctx>(null!);

export function UiProvider({ children }: { children: ReactNode }) {
  const t = useT();
  const [dlg, setDlg] = useState<(ConfirmOpts & { resolve: (v: boolean) => void }) | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [acked, setAcked] = useState(false);
  const confirm = useCallback((o: ConfirmOpts) => new Promise<boolean>((resolve) => { setAcked(false); setDlg({ ...o, resolve }); }), []);
  const toast = useCallback((ok: boolean, text: string) => {
    const id = Date.now() + Math.random();
    setToasts((ts) => [...ts, { id, ok, text }]);
    setTimeout(() => setToasts((ts) => ts.filter((x) => x.id !== id)), ok ? 3500 : 8000);
  }, []);
  const close = (v: boolean) => { dlg?.resolve(v); setDlg(null); };
  return (
    <UiCtx.Provider value={{ confirm, toast }}>
      {children}
      {dlg && (
        <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && close(false)} onKeyDown={(e) => e.key === "Escape" && close(false)}>
          <div className="modal" role="dialog" aria-modal="true">
            <h3>{dlg.danger && <AlertTriangle size={20} color="var(--bad)" />}{dlg.title}</h3>
            {dlg.body && <div className="modal-body">{dlg.body}</div>}
            {dlg.steps && dlg.steps.length > 0 && <ul>{dlg.steps.map((s, i) => <li key={i}>{s}</li>)}</ul>}
            {dlg.ack && <label className="modal-ack"><input type="checkbox" checked={acked} onChange={(e) => setAcked(e.target.checked)} />{dlg.ack}</label>}
            <div className="foot">
              <button autoFocus={!!dlg.ack} className="btn ghost" onClick={() => close(false)}>{t("Annuler")}</button>
              <button autoFocus={!dlg.ack} disabled={!!dlg.ack && !acked} className={`btn ${dlg.danger ? "danger solid" : "primary"}`} onClick={() => close(true)}>{dlg.confirm ?? t("Confirmer")}</button>
            </div>
          </div>
        </div>
      )}
      <div className="toasts" aria-live="polite">
        {toasts.map((x) => (
          <div key={x.id} className={`toast ${x.ok ? "" : "err"}`}>
            <span className="ti">{x.ok ? <CheckCircle2 size={18} /> : <XCircle size={18} />}</span>
            <span style={{ whiteSpace: "pre-wrap", wordBreak: "break-word" }}>{x.text}</span>
          </div>
        ))}
      </div>
    </UiCtx.Provider>
  );
}

export const useUi = () => useContext(UiCtx);

/** Confirm (optional) → run → toast. Returns [run, busyKey]. */
export function useRunner() {
  const { confirm, toast } = useUi();
  const t = useT();
  const [busy, setBusy] = useState<string | null>(null);
  const run = useCallback(
    async <T,>(key: string, fn: () => Promise<T>, opts?: { confirm?: ConfirmOpts; done?: (r: T) => string | void }) => {
      if (opts?.confirm && !(await confirm(opts.confirm))) return undefined;
      setBusy(key);
      try {
        const r = await fn();
        const msg = opts?.done?.(r);
        toast(true, msg || t("Fait"));
        return r;
      } catch (e) {
        toast(false, `${t("Erreur")} : ${String(e)}`);
        return undefined;
      } finally {
        setBusy(null);
      }
    },
    [confirm, toast, t],
  );
  return { run, busy };
}

export function BusyIcon({ on, icon }: { on: boolean; icon: ReactNode }) {
  return on ? <Loader2 size={15} className="spin" /> : <>{icon}</>;
}

// ---------- treemap with drill-down ----------

// one hue: area already encodes size; cycling hues would imply categories

/** Words of `s` in at most `max` lines of `n` characters, the last one cut with "…". */
function wrap(s: string, n: number, max: number): string[] {
  const lines: string[] = [];
  let cur = "";
  for (const w of s.split(/\s+/)) {
    const next = cur ? `${cur} ${w}` : w;
    if (next.length <= n) cur = next;
    else { if (cur) lines.push(cur); cur = w; }
  }
  if (cur) lines.push(cur);
  const out = lines.slice(0, max);
  const last = out.length - 1;
  if (lines.length > max || out[last].length > n) out[last] = out[last].slice(0, Math.max(1, n - 1)) + "…";
  return out;
}

function Cell(props: any) {
  const { x, y, width, height, name, size, depth, index, onPick, root, color, sub, icon } = props;
  if (depth !== 1 || width < 2 || height < 2) return null;
  const fill = color ?? "var(--s1)";
  const label = String(name);
  const txt = { fill: "#fff", style: { pointerEvents: "none" as const } };
  const sizeLine = `${bytes(size)}${root?.size ? ` · ${Math.round((size / root.size) * 100)} %` : ""}`;
  const chars = (w: number, px: number) => Math.floor(w / px);
  // layouts, best first: logo beside the name; logo above the name (when the name does not fit beside it); text only; logo only
  const side = icon && width > 110 && height > 44 && label.length <= chars(width - 52, 7.4);
  const stack = icon && !side && width > 64 && height > 96;
  const big = !side && !stack && width > 70 && height > 34;
  const small = !side && !stack && !big && width > 44 && height > 20 && !icon;
  const tiny = icon && !side && !stack && !big && width > 22 && height > 22;
  const L = stack ? Math.min(34, width - 20) : 28;
  let body: ReactNode = null;
  if (side) {
    body = (
      <>
        <image href={icon} x={x + 10} y={y + 10} width={L} height={L} {...txt} />
        <text x={x + 48} y={y + 22} {...txt} fontSize={12.5} fontWeight={600}>{label}</text>
        <text x={x + 48} y={y + 38} {...txt} fill="rgba(255,255,255,.85)" fontSize={11.5}>{sizeLine}</text>
        {sub && height > 62 && <text x={x + 10} y={y + 58} {...txt} fill="rgba(255,255,255,.7)" fontSize={11}>{wrap(String(sub), chars(width - 20, 6.4), 1)[0]}</text>}
      </>
    );
  } else if (stack) {
    const lines = wrap(label, chars(width - 20, 7.4), height > 130 ? 2 : 1);
    let ty = y + 12 + L + 18;
    body = (
      <>
        <image href={icon} x={x + 10} y={y + 12} width={L} height={L} {...txt} />
        {lines.map((l, i) => <text key={i} x={x + 10} y={ty + i * 16} {...txt} fontSize={12.5} fontWeight={600}>{l}</text>)}
        <text x={x + 10} y={(ty += lines.length * 16)} {...txt} fill="rgba(255,255,255,.85)" fontSize={11.5}>{width > 100 ? sizeLine : bytes(size)}</text>
        {sub && ty + 16 < y + height - 6 && <text x={x + 10} y={ty + 16} {...txt} fill="rgba(255,255,255,.7)" fontSize={11}>{wrap(String(sub), chars(width - 20, 6.4), 1)[0]}</text>}
      </>
    );
  } else if (big) {
    body = (
      <>
        <text x={x + 10} y={y + 20} {...txt} fontSize={12.5} fontWeight={600}>{wrap(label, chars(width - 20, 7.4), 1)[0]}</text>
        <text x={x + 10} y={y + 36} {...txt} fill="rgba(255,255,255,.85)" fontSize={11.5}>{sizeLine}</text>
        {sub && height > 58 && <text x={x + 10} y={y + 52} {...txt} fill="rgba(255,255,255,.7)" fontSize={11}>{wrap(String(sub), chars(width - 20, 6.4), 1)[0]}</text>}
      </>
    );
  } else if (tiny) {
    const t = Math.min(22, width - 8, height - 8);
    body = <image href={icon} x={x + (width - t) / 2} y={y + (height - t) / 2} width={t} height={t} {...txt} />;
  } else if (small) {
    body = <text x={x + 7} y={y + 15} {...txt} fontSize={10.5} fontWeight={600}>{wrap(label, chars(width - 12, 6.4), 1)[0]}</text>;
  }
  return (
    <g className="tm-cell" onClick={() => onPick(index)}>
      <rect x={x + 1} y={y + 1} width={Math.max(0, width - 2)} height={Math.max(0, height - 2)} rx={6} fill={fill} />
      {body}
      <title>{`${name} — ${bytes(size)}${sub ? ` · ${sub}` : ""}`}</title>
    </g>
  );
}

export function TreemapView({ root, onLeaf, height = 380 }: { root: TreeNode; onLeaf?: (n: TreeNode) => void; height?: number }) {
  const t = useT();
  const [trail, setTrail] = useState<TreeNode[]>([root]);
  const cur = trail[trail.length - 1] ?? root;
  if (trail[0] !== root) setTrail([root]);
  const data = (cur.children ?? []).filter((c) => c.size > 0).map((c) => ({ ...c, children: undefined, node: c }));
  const pick = (i: number) => {
    const n: TreeNode | undefined = data[i]?.node;
    if (n?.children?.length) setTrail([...trail, n]);
    else if (n) onLeaf?.(n);
  };
  return (
    <div>
      <div className="crumbs">
        {trail.map((n, i) => (
          <span key={i} className="row" style={{ gap: 4 }}>
            {i > 0 && <ChevronRight size={13} />}
            {i < trail.length - 1 ? <button onClick={() => setTrail(trail.slice(0, i + 1))}>{n.name}</button> : <b>{n.name}</b>}
          </span>
        ))}
        <span className="muted" style={{ marginLeft: "auto" }}>{bytes(cur.size)}</span>
      </div>
      {data.length === 0 ? (
        <div className="empty">{t("Rien dans cette catégorie.")}</div>
      ) : (
        <div style={{ height }}>
          <ResponsiveContainer>
            <RTreemap data={data} dataKey="size" isAnimationActive={false} content={<Cell onPick={pick} root={cur} />} />
          </ResponsiveContainer>
        </div>
      )}
    </div>
  );
}

export function ChartTip({ active, payload, label, fmt }: any) {
  if (!active || !payload?.length) return null;
  return (
    <div className="tip">
      <div className="t">{fmt ? fmt(label) : label}</div>
      {[...payload].reverse().map((p: any) => (
        <div className="r" key={p.dataKey}>
          <span className="sw" style={{ background: p.color }} />
          {p.name}
          <b>{bytes(p.value)}</b>
        </div>
      ))}
    </div>
  );
}

/** Menu of options opening on click (replaces a native <select>): a compact pill, or with `field` a full-size form field. */
export function PillMenu<T extends string>({ value, options, onChange, label, onOpenChange, field, width }: {
  value: T;
  options: { value: T; label: ReactNode; hint?: ReactNode; icon?: ReactNode; group?: string }[];
  onChange: (v: T) => void;
  label: string;
  onOpenChange?: (open: boolean) => void;
  field?: boolean;
  width?: number;
}) {
  const [open, setOpenState] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const setOpen = (o: boolean) => { setOpenState(o); onOpenChange?.(o); };
  useEffect(() => {
    if (!open) return;
    const items = () => [...(box.current?.querySelectorAll<HTMLButtonElement>(".pmenu-item") ?? [])];
    (items().find((b) => b.classList.contains("on")) ?? items()[0])?.focus();
    const close = (e: MouseEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") { setOpen(false); box.current?.querySelector<HTMLButtonElement>(".pmenu-btn")?.focus(); }
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const l = items(), i = l.indexOf(document.activeElement as HTMLButtonElement);
        l[(i + (e.key === "ArrowDown" ? 1 : l.length - 1)) % l.length]?.focus();
      }
    };
    document.addEventListener("mousedown", close);
    document.addEventListener("keydown", key);
    return () => { document.removeEventListener("mousedown", close); document.removeEventListener("keydown", key); };
  }, [open]);
  const cur = options.find((o) => o.value === value) ?? options[0];
  return (
    <div className={`pmenu ${field ? "field" : ""}`} ref={box} style={width ? { width } : undefined}>
      <button type="button" className={`pmenu-btn ${open ? "open" : ""}`} aria-haspopup="listbox" aria-expanded={open} aria-label={label} title={field ? undefined : label} onClick={() => setOpen(!open)}>
        {cur?.icon}<span className="pmenu-cur">{cur?.label}</span><ChevronDown size={13} className="chev-d" />
      </button>
      {open && (
        <div className="pmenu-list" role="listbox" aria-label={label}>
          {options.map((o, i) => (
            <div key={o.value} style={{ display: "contents" }}>
              {o.group && o.group !== options[i - 1]?.group && <div className="pmenu-group">{o.group}</div>}
              <button type="button" role="option" aria-selected={o.value === value} className={`pmenu-item ${o.value === value ? "on" : ""}`}
                onClick={() => { onChange(o.value); setOpen(false); }}>
                {o.icon && <span className="pmenu-ic">{o.icon}</span>}
                <span className="grow"><span className="pmenu-l">{o.label}</span>{o.hint && <span className="pmenu-h">{o.hint}</span>}</span>
                {o.value === value && <Check size={14} className="pmenu-check" />}
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

/** Number field with − / + buttons; typing is free and the value is clamped when the field is left (or Enter). */
export function NumberField({ value, onChange, min, max, step = 1, suffix, label, buttons = true }: {
  value: number; onChange: (v: number) => void; min: number; max: number; step?: number; suffix?: string; label?: string; buttons?: boolean;
}) {
  const [text, setText] = useState(String(value));
  useEffect(() => setText(String(value)), [value]);
  const commit = (v: number) => { const c = Math.min(max, Math.max(min, isNaN(v) ? value : v)); setText(String(c)); if (c !== value) onChange(c); };
  return (
    <div className="numf">
      {buttons && <button type="button" tabIndex={-1} aria-label="−" disabled={value <= min} onClick={() => commit(value - step)}><Minus size={13} /></button>}
      <input inputMode="decimal" aria-label={label} value={text} onChange={(e) => setText(e.target.value.replace(/[^\d.,]/g, ""))}
        onBlur={() => commit(parseFloat(text.replace(",", ".")))}
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
          if (e.key === "ArrowUp" || e.key === "ArrowDown") { e.preventDefault(); commit(value + (e.key === "ArrowUp" ? step : -step)); }
        }}
        style={{ width: `${Math.max(String(max).length, 2) + 1}ch` }} />
      {suffix && <span className="numf-suf">{suffix}</span>}
      {buttons && <button type="button" tabIndex={-1} aria-label="+" disabled={value >= max} onClick={() => commit(value + step)}><Plus size={13} /></button>}
    </div>
  );
}

/** Slider with a "Default" chip, same look as the WSL settings: at the default value it is shown ghosted; the chip resets it. */
export function RangeField({ value, onChange, min, max, step = 1, unit = "", def }: {
  value: number; onChange: (v: number) => void; min: number; max: number; step?: number; unit?: string; def: number;
}) {
  const t = useT();
  const isDef = value === def;
  const v = Math.min(max, Math.max(min, value));
  const p = ((v - min) / (max - min)) * 100;
  return (
    <div className={`wsl-slider ${isDef ? "auto" : ""}`}>
      <button type="button" className="auto-chip" aria-pressed={isDef} disabled={isDef} onClick={() => onChange(def)}
        title={isDef ? t("Valeur par défaut : glissez pour la changer") : t("Revenir à la valeur par défaut ({v})", { v: `${def}${unit && ` ${unit}`}` })}>
        {isDef ? <Wand2 size={12} /> : <RotateCcw size={12} />}{t("Par défaut")}
      </button>
      <div className="range-wrap">
        <input type="range" min={min} max={max} step={step} value={v} style={{ ["--p" as string]: `${p}%` }} onChange={(e) => onChange(+e.target.value)} aria-label={unit || undefined} />
        <div className="range-ends"><span>{min}{unit && ` ${unit}`}</span><span>{max}{unit && ` ${unit}`}</span></div>
      </div>
      <div className="range-val"><b>{value}</b>{unit && <small>{unit}</small>}</div>
    </div>
  );
}
