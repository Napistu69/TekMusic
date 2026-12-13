import { useEffect, useState } from "react";
import { Pause, Play, SkipBack, SkipForward, Shuffle, Repeat, Repeat1, Volume2, VolumeX, Mic2, SlidersHorizontal, ListMusic } from "lucide-react";
import { api } from "../lib/api";
import type { NowState, Repeat as RepeatMode } from "../lib/types";
import { formatTime, qualityLabel, clampVolume } from "../lib/logic";
import { Art } from "./Art";

const NEXT_REPEAT: Record<RepeatMode, RepeatMode> = { off: "all", all: "one", one: "off" };

/** The seek bar: drag freely, the jump happens on release. */
export function SeekBar({ now, compact }: { now: NowState | null; compact?: boolean }) {
  const pos = now?.status.positionMs ?? 0;
  const dur = now?.status.durationMs ?? now?.track?.durationMs ?? 0;
  const [drag, setDrag] = useState<number | null>(null);
  const shown = drag ?? pos;
  return (
    <div className={"seek" + (compact ? " compact" : "")}>
      <span className="small muted t">{formatTime(shown)}</span>
      <input type="range" min={0} max={Math.max(1, dur)} step={250} value={Math.min(shown, dur)} aria-label="Position" disabled={!dur}
        style={{ "--pct": (dur ? (100 * Math.min(shown, dur)) / dur : 0) + "%" } as React.CSSProperties}
        onChange={(e) => setDrag(Number(e.target.value))}
        onPointerUp={() => { if (drag != null) { void api.seek(drag); setTimeout(() => setDrag(null), 300); } }}
        onKeyUp={() => { if (drag != null) { void api.seek(drag); setDrag(null); } }} />
      <span className="small muted t">{formatTime(dur)}</span>
    </div>
  );
}

export function PlayerBar({ now, onAct, onOpenEq, lyricsOn, onToggleLyrics, onQueue, toast }: {
  now: NowState | null; onAct(a: "playPause" | "next" | "previous"): void; onOpenEq(): void; lyricsOn: boolean; onToggleLyrics(): void; onQueue(): void; toast(t: string, tone?: "info" | "error"): void;
}) {
  const t = now?.track ?? null;
  const [vol, setVol] = useState(now?.volume ?? 0.8);
  useEffect(() => { if (now) setVol(now.volume); }, [now?.volume]);
  const muted = now?.muted ?? false;
  const setV = (v: number, m: boolean) => { setVol(v); api.setVolume(clampVolume(v), m).catch((e) => toast(String(e), "error")); };
  const playing = now?.status.playing ?? false;
  return (
    <footer className="playerbar glass">
      <div className="pb-now">
        <Art hash={t?.art} size={128} className="pb-art" />
        <div className="pb-text">
          <b className="ellipsis">{t?.title ?? "Nothing playing"}</b>
          <span className="ellipsis muted small">{t ? t.artist + (t.album ? " · " + t.album : "") : "Pick a song and press play"}</span>
          {t ? <span className="ellipsis muted tiny-text">{qualityLabel(t)}{now?.status.eqEnabled ? " · EQ" : ""}</span> : null}
        </div>
      </div>
      <div className="pb-center">
        <div className="pb-buttons">
          <button className={"icon-btn ghost" + (now?.shuffle ? " on-accent" : "")} aria-pressed={!!now?.shuffle} title={"Shuffle " + (now?.shuffle ? "on" : "off")} aria-label="Shuffle" onClick={() => api.setShuffle(!now?.shuffle).catch((e) => toast(String(e), "error"))}><Shuffle className="icon" /></button>
          <button className="icon-btn" title="Previous" aria-label="Previous" onClick={() => onAct("previous")}><SkipBack className="icon" /></button>
          <button className="icon-btn big-play" title={playing ? "Pause" : "Play"} aria-label={playing ? "Pause" : "Play"} onClick={() => onAct("playPause")}>{playing ? <Pause className="icon" /> : <Play className="icon" />}</button>
          <button className="icon-btn" title="Next" aria-label="Next" onClick={() => onAct("next")}><SkipForward className="icon" /></button>
          <button className={"icon-btn ghost" + (now && now.repeat !== "off" ? " on-accent" : "")} title={"Repeat " + (now?.repeat ?? "off")} aria-label="Repeat" onClick={() => now && api.setRepeat(NEXT_REPEAT[now.repeat]).catch((e) => toast(String(e), "error"))}>{now?.repeat === "one" ? <Repeat1 className="icon" /> : <Repeat className="icon" />}</button>
        </div>
        <SeekBar now={now} />
      </div>
      <div className="pb-right">
        <button className={"icon-btn ghost" + (lyricsOn ? " on-accent" : "")} title="Lyrics" aria-label="Lyrics" onClick={onToggleLyrics}><Mic2 className="icon" /></button>
        <button className={"icon-btn ghost" + (now?.status.eqEnabled ? " on-accent" : "")} title="Equalizer" aria-label="Equalizer" onClick={onOpenEq}><SlidersHorizontal className="icon" /></button>
        <button className="icon-btn ghost" title="Queue" aria-label="Queue" onClick={onQueue}><ListMusic className="icon" /></button>
        <button className="icon-btn ghost" title={muted ? "Unmute" : "Mute"} aria-label={muted ? "Unmute" : "Mute"} onClick={() => setV(vol, !muted)}>{muted || vol === 0 ? <VolumeX className="icon" /> : <Volume2 className="icon" />}</button>
        <input type="range" className="vol" min={0} max={1} step={0.01} value={muted ? 0 : vol} aria-label="Volume" style={{ "--pct": (muted ? 0 : vol * 100) + "%" } as React.CSSProperties} onChange={(e) => setV(Number(e.target.value), false)} />
      </div>
    </footer>
  );
}
