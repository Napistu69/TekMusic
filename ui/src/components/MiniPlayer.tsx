import { useEffect, useState } from "react";
import { Pause, Play, SkipBack, SkipForward, Maximize2 } from "lucide-react";
import { api, isDesktop, onSettings } from "../lib/api";
import type { NowState } from "../lib/types";
import { applyTheme, normalizeSettings } from "../lib/theme";
import { Glyph, GLYPHS } from "./TitleBar";
import { Art } from "./Art";
import { SeekBar } from "./PlayerBar";

/** The frameless, always-on-top Mini-Player window (opened from the title bar or the tray). */
export function MiniPlayer() {
  const [now, setNow] = useState<NowState | null>(null);
  useEffect(() => {
    api.getSettings().then((s) => applyTheme(normalizeSettings(s))).catch(() => applyTheme(normalizeSettings(null)));
    const off = onSettings((s) => applyTheme(normalizeSettings(s)));
    const t = setInterval(() => api.now().then(setNow).catch(() => {}), 300);
    return () => { clearInterval(t); void off.then((f) => f()); };
  }, []);
  const close = () => { if (isDesktop) void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().close()); };
  const t = now?.track;
  const playing = now?.status.playing ?? false;
  return (
    <div className="mini" data-tauri-drag-region>
      <Art hash={t?.art} size={128} className="mini-art" />
      <div className="mini-main" data-tauri-drag-region>
        <div className="mini-top" data-tauri-drag-region>
          <div className="mini-text" data-tauri-drag-region>
            <b className="ellipsis" data-tauri-drag-region>{t?.title ?? "TekMusic"}</b>
            <span className="ellipsis muted small" data-tauri-drag-region>{t?.artist ?? "Nothing playing"}</span>
          </div>
          <button className="icon-btn tiny" title="Previous" aria-label="Previous" onClick={() => void api.action("previous")}><SkipBack className="icon" /></button>
          <button className="icon-btn big-play tiny" title={playing ? "Pause" : "Play"} aria-label={playing ? "Pause" : "Play"} onClick={() => void api.action("playPause")}>{playing ? <Pause className="icon" /> : <Play className="icon" />}</button>
          <button className="icon-btn tiny" title="Next" aria-label="Next" onClick={() => void api.action("next")}><SkipForward className="icon" /></button>
          <button className="icon-btn tiny ghost" title="Open TekMusic" aria-label="Open TekMusic" onClick={() => void api.showMain()}><Maximize2 className="icon" /></button>
          <button className="tb-ctl tb-close mini-x" aria-label="Close Mini-Player" title="Close" onClick={close}><Glyph d={GLYPHS.close} /></button>
        </div>
        <SeekBar now={now} compact />
      </div>
    </div>
  );
}
