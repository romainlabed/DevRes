import { ArrowLeftRight, Check } from "lucide-react";
import { Style, STYLES, styled } from "./accent";
import { Look } from "./api";
import { useT } from "./i18n";
import { Seg, Setting } from "./ui";

const same = (a: Look, b: Look) => a.accent.join() === b.accent.join() && a.backdrop === b.backdrop;
/** Name of a ready-made style, undefined for one made by the user. */
export const styleName = (l: Look): string | undefined => STYLES.flatMap((g) => g[1]).find((s) => same(s, l))?.name;

/** A small DevRes drawn with a style: same variables as the app, so it cannot lie. */
function StylePreview({ look }: { look: Look }) {
  return (
    <span {...styled(look, "style-prev")} aria-hidden>
      <span className="sp-side"><i className="on" /><i /><i /><i /></span>
      <span className="sp-main">
        <span className="sp-tiles"><i /><i /><i className="hero" /></span>
        <span className="sp-chart">
          <svg viewBox="0 0 100 40" preserveAspectRatio="none">
            {[["cpu", "0,22 18,12 34,20 52,8 70,17 86,6 100,13"], ["ram", "0,27 25,25 50,28 75,24 100,26"], ["gpu", "0,36 20,33 40,35 60,30 80,34 100,31"]].map(([k, p]) => <g key={k} style={{ color: `var(--c-${k})` }}><polygon points={`0,40 ${p} 100,40`} /><polyline points={p} /></g>)}
          </svg>
        </span>
      </span>
    </span>
  );
}

/** Ready-made styles, then any two colours and a background. `wait`: ms before saving, while a colour is dragged. */
export function StyleChoice({ value, onPick }: { value: Look; onPick: (l: Look, wait?: number) => void }) {
  const t = useT();
  const [a, b] = value.accent;
  const set = (p: Partial<Look>, wait?: number) => onPick({ accent: value.accent, backdrop: value.backdrop, ...p }, wait);
  return (
    <>
      {STYLES.map(([group, list]: [string, Style[]]) => (
        <div key={group}>
          <div className="section-sub">{t(group)}</div>
          <div className="styles">
            {list.map((s) => {
              const on = same(s, value);
              return (
                <button type="button" key={s.name} className={on ? "on" : ""} aria-pressed={on} onClick={() => set({ accent: s.accent, backdrop: s.backdrop })}>
                  <StylePreview look={s} />
                  <span className="style-name">{t(s.name)}{on && <Check size={16} />}</span>
                </button>
              );
            })}
          </div>
        </div>
      ))}
      <div className="section-sub">{t("Le vôtre")}</div>
      <div className="style-own">
        <StylePreview look={value} />
        <div className="grow">
          <Setting title={t("Couleurs")}>
            <div className="row" style={{ gap: 14 }}>
              <label className="color-pick">{t("Principale")}<input type="color" value={a} onChange={(e) => set({ accent: [e.target.value, b] }, 300)} /></label>
              <button type="button" className="btn ghost sm icon" title={t("Inverser les deux couleurs")} onClick={() => set({ accent: [b, a] })}><ArrowLeftRight size={15} /></button>
              <label className="color-pick">{t("Seconde")}<input type="color" value={b} onChange={(e) => set({ accent: [a, e.target.value] }, 300)} /></label>
            </div>
          </Setting>
          <Setting title={t("Fond")}>
            <Seg value={value.backdrop} onChange={(backdrop) => set({ backdrop })} options={[["neutral", t("Neutre")], ["tint", t("Teinté")], ["contrast", t("Contrasté")]]} />
          </Setting>
        </div>
      </div>
    </>
  );
}
