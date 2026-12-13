import { useEffect, useState } from "react";
import { FolderPlus, RefreshCw, Trash2, SlidersHorizontal, Gauge } from "lucide-react";
import { Modal } from "./Modal";
import { api, pickFolder, LINKS, VERSION } from "../lib/api";
import type { AppInfo, RootRow, Settings, ThemeName } from "../lib/types";
import { FONT_FAMILIES, MAX_FONT, MIN_FONT, THEMES, resolveTheme } from "../lib/theme";

export const SECTIONS = ["Library", "Playback", "Sound", "Lyrics", "Appearance", "Integration", "Network", "About"] as const;
export type Section = (typeof SECTIONS)[number];

/** Settings, grouped. Every change is saved at once. */
export function SettingsModal({ s, info, onChange, onClose, onOpenEq, onOpenRg, toast, libVersion }: {
  s: Settings; info: AppInfo | null; onChange(s: Settings): void; onClose(): void; onOpenEq(): void; onOpenRg(): void; toast(t: string, tone?: "info" | "error"): void; libVersion: number;
}) {
  const [sec, setSec] = useState<Section>("Library");
  const [roots, setRoots] = useState<RootRow[]>([]);
  const loadRoots = () => api.roots().then(setRoots).catch(() => setRoots([]));
  useEffect(() => { void loadRoots(); }, [libVersion]);
  const set = (p: Partial<Settings>) => onChange({ ...s, ...p });
  const rg = (p: Partial<Settings["replayGain"]>) => set({ replayGain: { ...s.replayGain, ...p } });
  const add = async () => { const p = await pickFolder(); if (p) api.addRoot(p).then(() => { void loadRoots(); toast("Added " + p + ". Scanning..."); }).catch((e) => toast(String(e), "error")); };
  const colour = (k: keyof Settings["custom"], v: string) => set({ theme: "custom", custom: { ...s.custom, [k]: v } });
  const tv = resolveTheme(s);
  return (
    <Modal title="Settings" onClose={onClose} wide>
      <div className="settings">
        <nav className="set-nav" aria-label="Settings sections">
          {SECTIONS.map((x) => <button key={x} className={"set-tab" + (x === sec ? " on" : "")} onClick={() => setSec(x)}>{x}</button>)}
        </nav>
        <div className="set-body">
          {sec === "Library" ? (
            <div className="set-group">
              <h3>Music folders</h3>
              {roots.map((r) => (
                <div key={r.id} className="root-row"><span className="ellipsis" title={r.path}>{r.path}</span><span className="muted small">{r.trackCount} tracks</span>
                  <button className="icon-btn tiny ghost" title="Stop watching this folder (files are not deleted)" aria-label="Remove folder" onClick={() => { if (confirm("Remove " + r.path + " from the library? Your files are not touched.")) api.removeRoot(r.id).then(loadRoots).catch((e) => toast(String(e), "error")); }}><Trash2 className="icon" /></button></div>
              ))}
              {!roots.length ? <p className="hint">No folders yet.</p> : null}
              <div className="row-btns"><button className="btn" onClick={() => void add()}><FolderPlus className="icon" />Add folder</button><button className="btn ghost" onClick={() => api.rescan().catch((e) => toast(String(e), "error"))}><RefreshCw className="icon" />Rescan now</button></div>
              <label className="check"><input type="checkbox" checked={s.scanOnStart} onChange={(e) => set({ scanOnStart: e.target.checked })} />Look for new and changed files when TekMusic starts</label>
              <p className="hint">Rescans are quick: files that have not changed are skipped. Moved files keep their play counts and ratings.</p>
            </div>
          ) : null}
          {sec === "Playback" ? (
            <div className="set-group">
              <h3>ReplayGain (even volume)</h3>
              <div className="seg" role="radiogroup">
                {(["auto", "track", "album", "off"] as const).map((m) => <button key={m} role="radio" aria-checked={s.replayGain.mode === m} className={s.replayGain.mode === m ? "on" : ""} onClick={() => rg({ mode: m })}>{{ auto: "Auto", track: "Track", album: "Album", off: "Off" }[m]}</button>)}
              </div>
              <p className="hint">Auto uses album gain when you play a whole album and track gain for mixes.</p>
              <div className="form-row">
                <label>Preamp (dB)<input type="number" step={0.5} min={-15} max={15} value={s.replayGain.preampDb} onChange={(e) => rg({ preampDb: Number(e.target.value) })} /></label>
                <label>Songs without gain info (dB)<input type="number" step={0.5} min={-15} max={15} value={s.replayGain.untaggedDb} onChange={(e) => rg({ untaggedDb: Number(e.target.value) })} /></label>
              </div>
              <label className="check"><input type="checkbox" checked={s.replayGain.preventClipping} onChange={(e) => rg({ preventClipping: e.target.checked })} />Prevent clipping (uses the peak level)</label>
              <div className="row-btns"><button className="btn ghost" onClick={onOpenRg}><Gauge className="icon" />Measure loudness of my library...</button></div>
              <h3>Resume</h3>
              <label className="check"><input type="checkbox" checked={s.resumeOnStart} onChange={(e) => set({ resumeOnStart: e.target.checked })} />Restore the queue and position when TekMusic starts</label>
            </div>
          ) : null}
          {sec === "Sound" ? (
            <div className="set-group">
              <h3>Equalizer</h3>
              <p>{s.eq.enabled ? "On: " + s.eq.preset : "Off"}</p>
              <div className="row-btns"><button className="btn" onClick={onOpenEq}><SlidersHorizontal className="icon" />Open the 10-band equalizer</button></div>
              <h3>Output</h3>
              <p className="hint">Playing through: {info?.audioBackend ?? "..."}. TekMusic follows the Windows default device and switches when it changes. Gapless playback is always on.</p>
            </div>
          ) : null}
          {sec === "Lyrics" ? (
            <div className="set-group">
              <label className="check"><input type="checkbox" checked={s.showLyrics} onChange={(e) => set({ showLyrics: e.target.checked })} />Show the lyrics pane</label>
              <label>Lyrics text size: {Math.round(s.lyricsFontScale * 100)}%<input type="range" min={0.7} max={2} step={0.05} value={s.lyricsFontScale} onChange={(e) => set({ lyricsFontScale: Number(e.target.value) })} /></label>
              <p className="hint">TekMusic reads a .lrc file with the same name as the song (Song.flac + Song.lrc), or lyrics stored in the song's tags. Use the -/+ buttons in the pane if lines are early or late; the fix is remembered per song.</p>
            </div>
          ) : null}
          {sec === "Appearance" ? (
            <div className="set-group">
              <h3>Theme</h3>
              <div className="theme-cards">
                {(["ember", "jungle"] as const).map((k) => { const v = THEMES[k].vars; return (
                  <button key={k} className={"theme-card" + (s.theme === k ? " on" : "")} style={{ background: "linear-gradient(140deg, " + v.bg1 + ", " + v.bg3 + ")", color: v.text }} onClick={() => set({ theme: k as ThemeName })}>
                    <span className="tc-chip" style={{ background: v.button, color: v.buttonText }}>Aa</span>{THEMES[k].label}
                  </button>); })}
                <button className={"theme-card" + (s.theme === "custom" ? " on" : "")} style={{ background: "linear-gradient(140deg, " + tv.bg1 + ", " + tv.bg3 + ")", color: tv.text }} onClick={() => set({ theme: "custom" })}>
                  <span className="tc-chip" style={{ background: tv.button, color: tv.buttonText }}>Aa</span>Custom
                </button>
              </div>
              <h3>Custom colours</h3>
              <div className="color-row">
                {(["text", "accent", "background", "button"] as const).map((k) => (
                  <label key={k} className="pick">{{ text: "Text", accent: "Accent", background: "Background", button: "Buttons" }[k]}
                    <input type="color" value={s.custom[k] ?? ({ text: tv.text, accent: tv.accent, background: tv.bg2, button: tv.button }[k])} onChange={(e) => colour(k, e.target.value)} />
                  </label>
                ))}
              </div>
              <div className="row-btns"><button className="btn small ghost" onClick={() => set({ custom: { text: null, accent: null, background: null, button: null } })}>Clear custom colours</button></div>
              <h3>Text</h3>
              <div className="form-row">
                <label>Font<select className="font-sel" value={s.fontFamily} onChange={(e) => set({ fontFamily: e.target.value })}>{FONT_FAMILIES.map((f) => <option key={f} value={f}>{f}</option>)}</select></label>
                <label>Size<select className="size-sel" value={s.fontSize} onChange={(e) => set({ fontSize: Number(e.target.value) })}>{Array.from({ length: MAX_FONT - MIN_FONT + 1 }, (_, i) => MIN_FONT + i).map((n) => <option key={n} value={n}>{n}</option>)}</select></label>
                <label>Spacing<select value={s.density} onChange={(e) => set({ density: e.target.value as Settings["density"] })}><option value="comfortable">Comfortable</option><option value="compact">Compact</option></select></label>
              </div>
              <label className="check"><input type="checkbox" checked={s.reduceGlass} onChange={(e) => set({ reduceGlass: e.target.checked })} />Reduce glass effects (plainer panels, lighter on older graphics cards)</label>
              <p className="hint">Everything scales with the text size, and the window stays sharp on 4K screens at any Windows scaling.</p>
            </div>
          ) : null}
          {sec === "Integration" ? (
            <div className="set-group">
              <label className="check"><input type="checkbox" checked={s.mediaKeys} onChange={(e) => set({ mediaKeys: e.target.checked })} />Keyboard media keys and the Windows "now playing" overlay (takes effect after a restart)</label>
              <p className="hint">Status: {info?.mediaKeys ?? "..."}</p>
              <label className="check"><input type="checkbox" checked={s.closeToTray} onChange={(e) => set({ closeToTray: e.target.checked })} />Closing the window keeps music playing in the tray</label>
              <label className="check"><input type="checkbox" checked={s.miniOnTop} onChange={(e) => set({ miniOnTop: e.target.checked })} />Keep the Mini-Player above other windows</label>
            </div>
          ) : null}
          {sec === "Network" ? (
            <div className="set-group">
              <h3>Network</h3>
              <p>Nothing here. TekMusic 0.1 makes no network connections at all: no account, no cloud, no lyrics or cover downloads, no telemetry.</p>
              <p className="hint">Allowed hosts: none.</p>
            </div>
          ) : null}
          {sec === "About" ? (
            <div className="set-group">
              <p><b>TekMusic {VERSION}</b> · MIT licence · © 2026 Napištu / TekTribe Ecosystem</p>
              <div className="row-btns">
                <button className="btn ghost" onClick={() => api.openUrl(LINKS.github).catch((e) => toast(String(e), "error"))}>GitHub</button>
                <button className="btn ghost" onClick={() => api.openUrl(LINKS.overseer).catch((e) => toast(String(e), "error"))}>overseer.ae</button>
              </div>
              <label className="check"><input type="checkbox" checked={s.updateCheck} onChange={(e) => set({ updateCheck: e.target.checked })} />Show a "Check for updates" button in About (opens the GitHub page in your browser; TekMusic itself never connects)</label>
              <label className="check"><input type="checkbox" checked={s.backupBeforeWrite} onChange={(e) => set({ backupBeforeWrite: e.target.checked })} />Tag editor: keep a .bak copy by default</label>
              {info ? <p className="hint">Library and settings: {info.dataDir}{info.portable ? " (portable mode)" : ""}</p> : null}
            </div>
          ) : null}
        </div>
      </div>
    </Modal>
  );
}
