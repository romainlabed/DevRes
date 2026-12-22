import { ArrowRight, Bell, BrushCleaning, Cpu, Database, Gamepad2, MemoryStick, Plus, Trash2, Zap } from "lucide-react";
import { ReactNode } from "react";
import { Rule } from "../api";
import { useSettings } from "../App";
import { useT } from "../i18n";
import { Card, NumberField, PillMenu, Switch } from "../ui";

const METRIC: Record<Rule["metric"], { label: string; icon: ReactNode; unit: string; def: number; max: number }> = {
  ram: { label: "RAM", icon: <MemoryStick size={15} />, unit: "%", def: 80, max: 99 },
  cpu: { label: "Processeur", icon: <Cpu size={15} />, unit: "%", def: 85, max: 99 },
  wsl_cache: { label: "Cache WSL", icon: <Database size={15} />, unit: "Go", def: 8, max: 512 },
};
const ACTION: Record<Rule["action"], [string, ReactNode]> = {
  notify: ["Me prévenir", <Bell size={15} />],
  drop_caches: ["Vider le cache WSL", <BrushCleaning size={15} />],
  profile: ["Proposer un profil", <Gamepad2 size={15} />],
};

/** "RAM above 80 % for 5 min → clear the WSL cache" */
export function RuleText({ rule: r }: { rule: Rule }) {
  const t = useT();
  const { settings: { profiles } } = useSettings();
  const m = METRIC[r.metric];
  const name = r.action === "profile" && profiles.find((p) => p.id === r.profile)?.name;
  return <>{t("{metric} au-dessus de {v} pendant {n} min", { metric: t(m.label), v: `${r.above} ${t(m.unit)}`, n: r.minutes })} → {t(ACTION[r.action][0])}{name && ` : ${name}`}</>;
}

/** Automatic tasks (rules.rs), in the Settings. */
export function RulesCard() {
  const t = useT();
  const { settings: { rules, profiles }, update } = useSettings();
  const set = (id: string, p: Partial<Rule>) => update({ rules: rules.map((r) => (r.id === id ? { ...r, ...p } : r)) });
  const add = (p: Partial<Rule> = {}) => update({ rules: [...rules, { id: crypto.randomUUID(), enabled: true, metric: "ram", above: 80, minutes: 5, action: "notify", profile: "", ...p }] });
  const ideas: Partial<Rule>[] = [{ action: "drop_caches" }, { metric: "wsl_cache", above: 8, minutes: 10, action: "drop_caches" }, { metric: "cpu", above: 85, minutes: 10 }];
  return (
    <Card title={t("Mes tâches")} icon={<Zap size={16} />} sub={t("Elles tournent dans Atlas, sans appel à l'IA. Une même tâche attend 30 min avant de recommencer.")}
      right={rules.length > 0 && <button className="btn sm" onClick={() => add()}><Plus size={14} />{t("Ajouter")}</button>}>
      {rules.map((r) => {
        const m = METRIC[r.metric];
        return (
          <div className={`rule ${r.enabled ? "" : "off"}`} key={r.id}>
            <div className="rule-part">
              <span>{t("Quand")}</span>
              <PillMenu field width={150} label={t("Quand")} value={r.metric} onChange={(k) => set(r.id, { metric: k, above: METRIC[k].def })} options={(Object.keys(METRIC) as Rule["metric"][]).map((k) => ({ value: k, label: t(METRIC[k].label), icon: METRIC[k].icon }))} />
              <span>{t("dépasse")}</span>
              <NumberField label={t("dépasse")} value={r.above} min={1} max={m.max} step={r.metric === "wsl_cache" ? 1 : 5} suffix={t(m.unit)} onChange={(v) => set(r.id, { above: v })} />
              <span>{t("pendant")}</span>
              <NumberField label={t("pendant")} value={r.minutes} min={1} max={240} suffix="min" onChange={(v) => set(r.id, { minutes: Math.round(v) })} />
            </div>
            <div className="rule-part">
              <ArrowRight size={16} className="rule-arrow" />
              <PillMenu field width={210} label={t("Action")} value={r.action} onChange={(a) => set(r.id, { action: a, profile: a === "profile" ? profiles[0]?.id ?? "" : "" })}
                options={(Object.keys(ACTION) as Rule["action"][]).filter((k) => k !== "profile" || profiles.length || r.action === k).map((k) => ({ value: k, label: t(ACTION[k][0]), icon: ACTION[k][1] }))} />
              {r.action === "profile" && <PillMenu field width={170} label={t("Profil")} value={r.profile} onChange={(p) => set(r.id, { profile: p })}
                options={[...(profiles.some((p) => p.id === r.profile) ? [] : [{ value: r.profile, label: t("Profil supprimé") }]), ...profiles.map((p) => ({ value: p.id, label: p.name }))]} />}
              <span className="grow" />
              <Switch checked={r.enabled} onChange={(v) => set(r.id, { enabled: v })} label={t("Active")} />
              <button className="btn ghost sm icon" title={t("Supprimer")} onClick={() => update({ rules: rules.filter((x) => x.id !== r.id) })}><Trash2 size={15} /></button>
            </div>
          </div>
        );
      })}
      {!rules.length && (
        <div className="rule-ideas">
          {ideas.map((i, n) => <button key={n} onClick={() => add(i)}><span className="icon-chip">{ACTION[i.action ?? "notify"][1]}</span><b><RuleText rule={{ id: "", enabled: true, metric: "ram", above: 80, minutes: 5, action: "notify", profile: "", ...i }} /></b><Plus size={16} /></button>)}
        </div>
      )}
    </Card>
  );
}
