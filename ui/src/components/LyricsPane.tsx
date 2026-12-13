import { useEffect, useRef, useState } from "react";
import { Minus, Plus, RotateCcw, X } from "lucide-react";
import { api } from "../lib/api";
import type { TrackLyrics, TrackRow } from "../lib/types";
import { lineAt, nudgeOffset, wordAt } from "../lib/logic";

/** Synced lyrics from a .lrc next to the song (or the embedded lyrics). The current line glows. */
export function LyricsPane({ track, positionMs, scale, onClose, toast }: { track: TrackRow | null; positionMs: number; scale: number; onClose(): void; toast(t: string, tone?: "info" | "error"): void }) {
  const [data, setData] = useState<TrackLyrics | null>(null);
  const [offset, setOffset] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    setData(null);
    if (!track) return;
    api.lyrics(track.id).then((d) => { setData(d); setOffset(d.offsetMs); }).catch((e) => toast(String(e), "error"));
  }, [track?.id]);
  const ly = data?.lyrics ?? null;
  const cur = lineAt(ly, positionMs, offset);
  const word = wordAt(ly, cur, positionMs, offset);
  useEffect(() => {
    if (cur == null) return;
    listRef.current?.querySelector<HTMLElement>('[data-line="' + cur + '"]')?.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [cur]);
  const save = (v: number) => { setOffset(v); if (track) api.setLyricsOffset(track.id, v).catch((e) => toast(String(e), "error")); };
  return (
    <aside className="lyrics glass" style={{ fontSize: scale + "rem" }} aria-label="Lyrics">
      <header className="lyrics-head">
        <b>Lyrics</b>
        {ly?.synced ? (
          <span className="offset" title="Lyrics early or late? Nudge them. Saved for this song.">
            <button className="icon-btn tiny" aria-label="Lyrics earlier" onClick={() => save(nudgeOffset(offset, -1))}><Minus className="icon" /></button>
            <span className="small">{(offset >= 0 ? "+" : "") + (offset / 1000).toFixed(2)} s</span>
            <button className="icon-btn tiny" aria-label="Lyrics later" onClick={() => save(nudgeOffset(offset, 1))}><Plus className="icon" /></button>
            <button className="icon-btn tiny ghost" aria-label="Reset offset" title="Reset" onClick={() => save(0)}><RotateCcw className="icon" /></button>
          </span>
        ) : null}
        <button className="icon-btn tiny ghost" aria-label="Hide lyrics" title="Hide lyrics" onClick={onClose}><X className="icon" /></button>
      </header>
      <div ref={listRef} className="lyrics-body">
        {!track ? <p className="muted">Nothing playing.</p> : !ly ? <p className="muted">No lyrics for this song. Put a .lrc file with the same name next to it, or add lyrics in the tag editor.</p> :
          ly.lines.map((l, i) => (
            <p key={i} data-line={i} className={"lline" + (i === cur ? " now" : "") + (cur != null && i < cur ? " past" : "")}
              onClick={() => { if (l.timeMs != null) api.seek(Math.max(0, l.timeMs - offset)); }}>
              {i === cur && l.words.length ? l.words.map((w, k) => <span key={k} className={k <= word ? "w on" : "w"}>{w.text}</span>) : (l.text || "\u00a0")}
            </p>
          ))}
      </div>
      {ly ? <footer className="hint small">{ly.synced ? "Synced" : "Plain"} lyrics from {ly.source === "sidecar" ? "the .lrc file" : "the song's tags"}{ly.synced ? " · click a line to jump" : ""}</footer> : null}
    </aside>
  );
}
