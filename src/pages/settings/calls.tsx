import { AnimatePresence, motion } from "motion/react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/ipc";
import { useApp } from "@/stores/app";
import { hasCap, useGameCaps } from "@/hooks/useGameCaps";
import { useExpert } from "./expert";
import type { CallDef } from "@/lib/bindings/CallDef";
import type { CallOverride } from "@/lib/bindings/CallOverride";
import type { EffectiveCall } from "@/lib/bindings/EffectiveCall";
import type { Frequency } from "@/lib/bindings/Frequency";
import type { Priority } from "@/lib/bindings/Priority";
import type { SessionKind } from "@/lib/bindings/SessionKind";
import { Badge, Button, Card, Field, Icon, NumberInput, Segmented, Select, Slider, TextInput, Toggle, cx } from "@/components/ui";
import { useSettings } from "./basic";

/** Coaching modules: one switch silences all calls of an area (catalog `module`). */
const MODULES: { id: string; icon: string }[] = [
  { id: "safety", icon: "M12 3l8 3v6c0 4.5-3.4 8.3-8 9-4.6-.7-8-4.5-8-9V6z" },
  { id: "fuel", icon: "M5 21V5a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2v16M3 21h14M15 9h2a2 2 0 0 1 2 2v5a1.5 1.5 0 0 0 3 0V8l-3-3M8 7h4" },
  { id: "tyres", icon: "M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zm0-5a4 4 0 1 0 0-8 4 4 0 0 0 0 8z" },
  { id: "driving", icon: "M4 18c3 0 4-3 6-6s4-6 10-6M4 6h4m8 12h4" },
  { id: "gaps", icon: "M3 12h6m6 0h6M9 8l-4 4 4 4m6-8l4 4-4 4" },
  { id: "pit", icon: "M14.7 6.3a4 4 0 0 0 5 5L21 13l-8 8-4-4 8-8zM3 21l5-5" },
  { id: "practice_quali", icon: "M12 21a8 8 0 1 0 0-16 8 8 0 0 0 0 16zm0-8V9m-2-6h4" },
  { id: "session", icon: "M5 4h14v16H5zM9 8h6m-6 4h6m-6 4h3" },
];

const GROUP_ORDER = ["session", "spotter", "flags", "race", "fuel_pit", "car", "weather", "performance", "quali", "prepost", "commands"];
const PRIORITIES: Priority[] = ["critical", "answer", "high", "normal", "info"];
const SESSIONS: SessionKind[] = ["practice", "qualifying", "race"];

function freqKind(f: Frequency): "always" | "every_n_laps" | "on_request" {
  return f.kind;
}

function CallRow({ def, eff }: { def: CallDef; eff: EffectiveCall }) {
  const { t } = useTranslation();
  const [, up] = useSettings();
  const [open, setOpen] = useState(false);
  const [preview, setPreview] = useState<string | null>(null);
  const spotter = def.priority === "spotter";
  const setO = (patch: Partial<CallOverride>) =>
    up((x) => {
      const cur: CallOverride = x.calls.overrides[def.id] ?? { thresholds: {} };
      return { ...x, calls: { ...x.calls, overrides: { ...x.calls.overrides, [def.id]: { ...cur, ...patch, thresholds: { ...cur.thresholds, ...(patch.thresholds ?? {}) } } } } };
    });
  const reset = () =>
    up((x) => {
      const o = { ...x.calls.overrides };
      delete o[def.id];
      return { ...x, calls: { ...x.calls, overrides: o } };
    });
  return (
    <div className="border-t border-line/60 py-2">
      <div className="flex items-center gap-3">
        <button onClick={() => setOpen(!open)} className="flex min-w-0 flex-1 items-center gap-2 text-left">
          <motion.svg animate={{ rotate: open ? 90 : 0 }} width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.5" className="shrink-0 text-dim">
            <path d="M9 6l6 6-6 6" />
          </motion.svg>
          <span className="truncate text-sm">{t(`call.${def.id}`, { defaultValue: def.id })}</span>
        </button>
        <Badge tone={eff.priority === "critical" ? "danger" : eff.priority === "spotter" ? "purple" : eff.priority === "high" ? "accent" : "dim"}>{t(`priority.${eff.priority}`)}</Badge>
        <Button small variant="ghost" onClick={() => void api.previewCall(def.id).then(setPreview).catch(() => setPreview(null))}>▶</Button>
        <Toggle checked={eff.enabled} onChange={(v) => setO({ enabled: v })} />
      </div>
      <AnimatePresence>
        {preview && <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} className="ml-6 mt-1 text-xs italic text-data">„{preview}“</motion.div>}
      </AnimatePresence>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div initial={{ opacity: 0, y: -6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} className="ml-6 mt-2 rounded-xl border border-line bg-surface-2/50 p-3">
            {!spotter && (
              <Field label={t("calls.priority")}>
                <Select value={eff.priority} onChange={(v) => setO({ priority: v })} options={PRIORITIES.map((p) => ({ value: p, label: t(`priority.${p}`) }))} />
              </Field>
            )}
            <Field label={t("calls.frequency")}>
              <div className="flex items-center gap-2">
                <Segmented value={freqKind(eff.frequency)} onChange={(k) => setO({ frequency: k === "every_n_laps" ? { kind: k, n: eff.frequency.kind === "every_n_laps" ? eff.frequency.n : 3 } : { kind: k } })} options={[{ value: "always", label: t("calls.always") }, { value: "every_n_laps", label: t("calls.everyN") }, { value: "on_request", label: t("calls.onRequest") }]} />
                {eff.frequency.kind === "every_n_laps" && <NumberInput value={eff.frequency.n} min={1} max={50} onChange={(n) => setO({ frequency: { kind: "every_n_laps", n } })} />}
              </div>
            </Field>
            <Field label={t("calls.cooldown")}>
              <NumberInput value={eff.cooldownS} min={0} max={3600} onChange={(v) => setO({ cooldown_s: v })} />
            </Field>
            <Field label={t("calls.expiry")} hint={t("calls.expiryHint")}>
              <NumberInput value={eff.expiryS} min={1} max={600} onChange={(v) => setO({ expiry_s: v })} />
            </Field>
            {!spotter && (
              <Field label={t("calls.excited")} hint={t("calls.excitedHint")}>
                <Toggle checked={eff.excited} onChange={(v) => setO({ excited: v })} />
              </Field>
            )}
            {!spotter && (
              <Field label={t("calls.voice")}>
                <Segmented value={eff.voice} onChange={(v) => setO({ voice: v })} options={[{ value: "engineer", label: t("voices.engineer") }, { value: "spotter", label: t("voices.spotter") }]} />
              </Field>
            )}
            <Field label={t("calls.sessions")}>
              <div className="flex gap-1.5">
                {SESSIONS.map((k) => {
                  const on = eff.sessions.includes(k);
                  return (
                    <button key={k} onClick={() => setO({ sessions: on ? eff.sessions.filter((x) => x !== k) : [...eff.sessions, k] })} className={cx("rounded-full border px-2.5 py-0.5 text-xs", on ? "border-accent/60 bg-accent/10 text-accent" : "border-line text-dim")}>
                      {t(`sessionKind.${k}`)}
                    </button>
                  );
                })}
              </div>
            </Field>
            {Object.entries(def.thresholds).map(([name, th]) => (
              <Field key={name} label={t(`threshold.${name}`, { defaultValue: name })} hint={th.unit}>
                <Slider value={eff.thresholds[name] ?? th.default} min={th.min} max={th.max} step={th.step} onChange={(v) => setO({ thresholds: { [name]: v } })} />
              </Field>
            ))}
            <div className="mt-2 text-right">
              <Button small variant="ghost" onClick={reset}>{t("calls.reset")}</Button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export function CallsSection() {
  const { t, i18n } = useTranslation();
  const [s, up] = useSettings();
  const catalog = useApp((x) => x.catalog);
  // Calls the selected game cannot deliver are not shown at all.
  const caps = useGameCaps();
  const expert = useExpert();
  const [single, setSingle] = useState(false);
  const showSingle = expert || single;
  const [q, setQ] = useState("");
  const [presetName, setPresetName] = useState("");
  const groups = useMemo(() => {
    const m = new Map<string, CallDef[]>();
    for (const c of catalog?.calls ?? []) {
      if (!hasCap(caps, c.requires)) continue;
      const label = t(`call.${c.id}`, { defaultValue: c.id }).toLowerCase();
      if (q && !c.id.includes(q.toLowerCase()) && !label.includes(q.toLowerCase())) continue;
      m.set(c.group, [...(m.get(c.group) ?? []), c]);
    }
    return [...m.entries()].sort((a, b) => GROUP_ORDER.indexOf(a[0]) - GROUP_ORDER.indexOf(b[0]));
  }, [catalog, q, t, caps]);
  if (!catalog) return null;
  const setGroup = (ids: string[], enabled: boolean) =>
    up((x) => {
      const o = { ...x.calls.overrides };
      for (const id of ids) o[id] = { ...(o[id] ?? { thresholds: {} }), enabled };
      return { ...x, calls: { ...x.calls, overrides: o } };
    });
  const presets = [...catalog.presets.map((p) => ({ value: p.id, label: i18n.language === "de" ? p.name.de : p.name.en })), ...Object.entries(s.calls.custom_presets).map(([id, p]) => ({ value: id, label: `★ ${p.name}` }))];
  return (
    <>
      <Card title={t("calls.presets")}>
        <Field label={t("calls.activePreset")} hint={t("calls.presetHint")}>
          <Select value={s.calls.preset} onChange={(v) => up((x) => ({ ...x, calls: { ...x.calls, preset: v } }))} options={presets} />
        </Field>
        <div className="mt-2 flex gap-2">
          <TextInput value={presetName} onChange={setPresetName} placeholder={t("calls.presetName")} className="flex-1" />
          <Button
            disabled={!presetName.trim()}
            onClick={() => {
              const id = `custom_${presetName.trim().toLowerCase().replace(/\W+/g, "_")}`;
              up((x) => ({ ...x, calls: { ...x.calls, preset: id, custom_presets: { ...x.calls.custom_presets, [id]: { name: presetName.trim(), overrides: { ...x.calls.overrides } } }, overrides: {} } }));
              setPresetName("");
            }}
          >
            {t("calls.savePreset")}
          </Button>
          <Button variant="ghost" onClick={() => up((x) => ({ ...x, calls: { ...x.calls, overrides: {} } }))}>{t("calls.resetAll")}</Button>
        </div>
      </Card>
      <Card title={t("calls.modules")} subtitle={t("calls.modulesHint")}>
        <div className="grid gap-x-6 sm:grid-cols-2">
          {MODULES.map((m) => (
            <div key={m.id} className="flex items-center gap-3">
              <Icon d={m.icon} size={16} className="shrink-0 text-dim" />
              <div className="min-w-0 flex-1">
                <Toggle
                  checked={s.calls.modules[m.id] !== false}
                  onChange={(v) => up((x) => ({ ...x, calls: { ...x.calls, modules: { ...x.calls.modules, [m.id]: v } } }))}
                  label={t(`module.${m.id}`)}
                  hint={t(`moduleHint.${m.id}`)}
                />
              </div>
            </div>
          ))}
        </div>
      </Card>
      {!expert && (
        <div className="flex items-center justify-between gap-3">
          <p className="text-sm text-dim">{t("calls.simpleHint")}</p>
          <Button small variant="ghost" onClick={() => setSingle((v) => !v)}>{single ? t("calls.hideSingle") : t("calls.showSingle")}</Button>
        </div>
      )}
      {showSingle && <TextInput value={q} onChange={setQ} placeholder={t("calls.search")} className="w-full" />}
      {showSingle && groups.map(([group, defs]) => (
        <Card
          key={group}
          title={t(`group.${group}`)}
          actions={
            <div className="flex gap-1">
              <Button small variant="ghost" onClick={() => setGroup(defs.map((d) => d.id), true)}>{t("calls.allOn")}</Button>
              <Button small variant="ghost" onClick={() => setGroup(defs.map((d) => d.id), false)}>{t("calls.allOff")}</Button>
            </div>
          }
        >
          {defs.map((d) => {
            const eff = catalog.effective[d.id];
            return eff ? <CallRow key={d.id} def={d} eff={eff} /> : null;
          })}
        </Card>
      ))}
    </>
  );
}
