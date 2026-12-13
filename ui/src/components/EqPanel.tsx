import { useEffect, useState } from "react";
import { Save, Trash2 } from "lucide-react";
import { Modal } from "./Modal";
import { api } from "../lib/api";
import type { EqPreset, EqSettings } from "../lib/types";
import { EQ_LABELS, curvePath, effectivePreamp } from "../lib/logic";

/** The 10-band equalizer (31 Hz to 16 kHz, +/-12 dB). Changes are heard at once, without clicks. */
export function EqPanel({ eq, onChange, onClose, toast }: { eq: EqSettings; onChange(e: EqSettings): void; onClose(): void; toast(t: string, tone?: "info" | "error"): void }) {
  const [presets, setPresets] = useState<EqPreset[]>([]);
  const load = () => api.eqPresets().then(setPresets).catch(() => setPresets([]));
  useEffect(() => { void load(); }, []);
  const set = (p: Partial<EqSettings>) => onChange({ ...eq, ...p });
  const band = (i: number, v: number) => set({ bandsDb: eq.bandsDb.map((b, k) => (k === i ? v : b)), preset: "Custom", enabled: true });
  const pick = (name: string) => { const p = presets.find((x) => x.name === name); if (p) set({ bandsDb: p.bandsDb.slice(), preampDb: p.preampDb, preset: p.name, enabled: true }); };
  const cur = presets.find((p) => p.name === eq.preset);
  const save = () => { const n = prompt("Name for this EQ preset:", ""); if (n) api.saveEqPreset(n, eq.preampDb, eq.bandsDb).then(() => { set({ preset: n }); void load(); }).catch((e) => toast(String(e), "error")); };
  const del = () => { if (cur && !cur.builtin) api.deleteEqPreset(cur.name).then(() => { set({ preset: "Custom" }); void load(); }).catch((e) => toast(String(e), "error")); };
  const W = 600, H = 120;
  return (
    <Modal title="10-Band Equalizer" onClose={onClose} wide>
      <div className="eq">
        <div className="form-row">
          <label className="check"><input type="checkbox" checked={eq.enabled} onChange={(e) => set({ enabled: e.target.checked })} />Equalizer on</label>
          <label className="inline">Preset
            <select value={cur ? eq.preset : "Custom"} onChange={(e) => pick(e.target.value)}>
              {!cur ? <option value="Custom">Custom</option> : null}
              {presets.map((p) => <option key={p.name} value={p.name}>{p.name}{p.builtin ? "" : " (yours)"}</option>)}
            </select>
          </label>
          <button className="btn small ghost" onClick={save}><Save className="icon" />Save as preset</button>
          {cur && !cur.builtin ? <button className="btn small ghost danger" onClick={del}><Trash2 className="icon" />Delete preset</button> : null}
        </div>
        <svg className={"eq-curve" + (eq.enabled ? "" : " off")} viewBox={"0 0 " + W + " " + H} preserveAspectRatio="none" aria-hidden="true">
          <line x1="0" x2={W} y1={H / 2} y2={H / 2} className="eq-zero" />
          <path d={curvePath(eq.bandsDb, W, H)} className="eq-line" />
        </svg>
        <div className="eq-bands">
          <div className="eq-band pre">
            <span className="small">{(eq.preampDb >= 0 ? "+" : "") + eq.preampDb.toFixed(1)}</span>
            <input type="range" className="vslider" min={-12} max={12} step={0.5} value={eq.preampDb} aria-label="Preamp" onChange={(e) => set({ preampDb: Number(e.target.value) })} />
            <span className="muted small">Pre</span>
          </div>
          {eq.bandsDb.map((b, i) => (
            <div key={i} className="eq-band">
              <span className="small">{(b >= 0 ? "+" : "") + b.toFixed(1)}</span>
              <input type="range" className="vslider" min={-12} max={12} step={0.5} value={b} aria-label={EQ_LABELS[i] + " Hz"} onChange={(e) => band(i, Number(e.target.value))} onDoubleClick={() => band(i, 0)} />
              <span className="muted small">{EQ_LABELS[i]}</span>
            </div>
          ))}
        </div>
        <div className="form-row">
          <label className="check"><input type="checkbox" checked={eq.autoPreamp} onChange={(e) => set({ autoPreamp: e.target.checked })} />Prevent clipping (lowers the volume by the biggest boost)</label>
          <span className="muted small">Applied preamp: {effectivePreamp(eq).toFixed(1)} dB</span>
          <button className="btn small ghost" onClick={() => set({ bandsDb: Array(10).fill(0), preampDb: 0, preset: "Flat" })}>Reset to flat</button>
        </div>
        <p className="hint">Double-click a slider to put it back to 0. Switching the equalizer off passes the sound through untouched.</p>
      </div>
    </Modal>
  );
}
