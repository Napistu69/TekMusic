import { useEffect, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { MoreHorizontal, Play, Volume2, FileText } from "lucide-react";
import type { TrackRow } from "../lib/types";
import { formatTime } from "../lib/logic";

export interface TrackSource {
  total: number;
  rowAt(i: number): TrackRow | undefined;
  /** Ask for rows start..=end to be loaded (paged sources); static lists ignore it. */
  need?(start: number, end: number): void;
}

export function staticSource(rows: TrackRow[]): TrackSource {
  return { total: rows.length, rowAt: (i) => rows[i] };
}

export interface RowMenuItem { label: string; run(t: TrackRow, index: number): void; danger?: boolean }

/** A virtualized track list: only the rows on screen exist, so 50,000+ tracks scroll smoothly. */
export function TrackTable({ source, playingId, onPlay, menu, showAlbum = true, showNo = false, empty }: {
  source: TrackSource; playingId: number | null; onPlay(index: number): void; menu: RowMenuItem[]; showAlbum?: boolean; showNo?: boolean; empty?: React.ReactNode;
}) {
  const parentRef = useRef<HTMLDivElement>(null);
  const rowH = parseFloat(getComputedStyle(document.documentElement).fontSize || "14") * 2.35;
  const v = useVirtualizer({ count: source.total, getScrollElement: () => parentRef.current, estimateSize: () => rowH, overscan: 12 });
  const items = v.getVirtualItems();
  const first = items[0]?.index ?? 0, last = items[items.length - 1]?.index ?? -1;
  useEffect(() => { if (last >= first) source.need?.(first, last); }, [first, last, source]);
  const [open, setOpen] = useState<{ i: number; x: number; y: number } | null>(null);
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(null);
    window.addEventListener("mousedown", close);
    window.addEventListener("blur", close);
    return () => { window.removeEventListener("mousedown", close); window.removeEventListener("blur", close); };
  }, [open]);
  if (source.total === 0 && empty) return <div className="empty">{empty}</div>;
  const cls = "trow" + (showAlbum ? "" : " no-album") + (showNo ? " with-no" : "");
  return (
    <div className="ttable">
      <div className={cls + " thead"}>
        {showNo ? <span className="c-no">#</span> : null}<span className="c-title">Title</span><span className="c-artist">Artist</span>{showAlbum ? <span className="c-album">Album</span> : null}<span className="c-q">Quality</span><span className="c-dur">Time</span><span />
      </div>
      <div ref={parentRef} className="tbody" role="list">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {items.map((it) => {
            const t = source.rowAt(it.index);
            const playing = t != null && t.id === playingId;
            return (
              <div key={it.key} role="listitem" className={cls + (playing ? " playing" : "") + (t?.missing ? " missing" : "")} style={{ position: "absolute", top: 0, left: 0, right: 0, height: it.size, transform: "translateY(" + it.start + "px)" }}
                onDoubleClick={() => t && onPlay(it.index)}
                onContextMenu={(e) => { if (!t) return; e.preventDefault(); setOpen({ i: it.index, x: e.clientX, y: e.clientY }); }}>
                {t ? (
                  <>
                    {showNo ? <span className="c-no muted">{t.trackNo || ""}</span> : null}
                    <span className="c-title ellipsis">
                      <button className="row-play" title="Play" aria-label={"Play " + t.title} onClick={() => onPlay(it.index)}>{playing ? <Volume2 className="icon" /> : <Play className="icon" />}</button>
                      <span className="ellipsis">{t.title}</span>{t.hasLrc || t.hasEmbeddedLyrics ? <FileText className="icon tiny-icon" aria-label="has lyrics" /> : null}
                    </span>
                    <span className="c-artist ellipsis muted">{t.artist}</span>
                    {showAlbum ? <span className="c-album ellipsis muted">{t.album}</span> : null}
                    <span className="c-q ellipsis muted small">{t.codec}{t.lossless ? " · lossless" : ""}</span>
                    <span className="c-dur muted">{formatTime(t.durationMs)}</span>
                    <button className="icon-btn ghost tiny" aria-label="More" title="More" onClick={(e) => { e.stopPropagation(); const r = (e.currentTarget as HTMLElement).getBoundingClientRect(); setOpen({ i: it.index, x: r.left, y: r.bottom }); }} onMouseDown={(e) => e.stopPropagation()}><MoreHorizontal className="icon" /></button>
                  </>
                ) : <span className="c-title muted">...</span>}
              </div>
            );
          })}
        </div>
      </div>
      {open ? (
        <div className="menu glass" style={{ left: Math.min(open.x, window.innerWidth - 220), top: Math.min(open.y, window.innerHeight - menu.length * 34 - 16) }} onMouseDown={(e) => e.stopPropagation()}>
          {menu.map((m) => (
            <button key={m.label} className={"menu-item" + (m.danger ? " danger" : "")} onClick={() => { const t = source.rowAt(open.i); setOpen(null); if (t) m.run(t, open.i); }}>{m.label}</button>
          ))}
        </div>
      ) : null}
    </div>
  );
}

/** A paged source for the big Tracks view: rows are fetched 200 at a time as you scroll. */
export function usePagedTracks(total: number, fetch: (offset: number, limit: number) => Promise<TrackRow[]>, key: string): TrackSource {
  const PAGE = 200;
  const pages = useRef(new Map<number, TrackRow[]>());
  const loading = useRef(new Set<number>());
  const [, setTick] = useState(0);
  useEffect(() => { pages.current.clear(); loading.current.clear(); setTick((x) => x + 1); }, [key, total]);
  const [src] = useState<{ cur: TrackSource | null }>({ cur: null });
  src.cur = {
    total,
    rowAt: (i) => pages.current.get(Math.floor(i / PAGE))?.[i % PAGE],
    need: (start, end) => {
      for (let p = Math.floor(start / PAGE); p <= Math.floor(end / PAGE); p++) {
        if (pages.current.has(p) || loading.current.has(p)) continue;
        loading.current.add(p);
        const k = key;
        fetch(p * PAGE, PAGE).then((rows) => { if (k !== key) return; pages.current.set(p, rows); setTick((x) => x + 1); }).catch(() => {}).finally(() => loading.current.delete(p));
      }
    },
  };
  return src.cur;
}
