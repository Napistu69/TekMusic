import { useEffect, useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Download, Play, Plus, Trash2, Upload, X, Shuffle, Repeat, Repeat1, Save, Pencil } from "lucide-react";
import { api, pickPlaylistFile, pickSavePlaylist } from "../lib/api";
import type { PlaylistItem, PlaylistRow, QueueView as Q, Repeat as RepeatMode } from "../lib/types";
import { formatTime, moveItem } from "../lib/logic";
import { rowMenu, type ViewCtx } from "../lib/ctx";
import { Modal } from "./Modal";
import { TrackTable, staticSource } from "./TrackTable";

const err = (ctx: ViewCtx) => (e: unknown) => ctx.toast(String(e), "error");

export function PlaylistsView({ ctx }: { ctx: ViewCtx }) {
  const [lists, setLists] = useState<PlaylistRow[]>([]);
  const [sel, setSel] = useState<number | null>(null);
  const [items, setItems] = useState<PlaylistItem[]>([]);
  const [tick, setTick] = useState(0);
  const refresh = () => setTick((x) => x + 1);
  useEffect(() => { api.playlists().then((l) => { setLists(l); if (l.length && (sel == null || !l.some((x) => x.id === sel))) setSel(l[0].id); if (!l.length) setSel(null); }).catch(err(ctx)); }, [tick, ctx.libVersion]);
  useEffect(() => { if (sel != null) api.playlistItems(sel).then(setItems).catch(err(ctx)); else setItems([]); }, [sel, tick, ctx.libVersion]);
  const cur = lists.find((l) => l.id === sel) ?? null;
  const playable = items.filter((i) => i.track && !i.track.missing);
  const ids = playable.map((i) => i.track!.id);
  const src = useMemo(() => staticSource(items.filter((i) => i.track).map((i) => i.track!)), [items]);
  const create = () => { const n = prompt("Name for the new playlist:", "New playlist"); if (n) api.createPlaylist(n).then((id) => { setSel(id); refresh(); }).catch(err(ctx)); };
  const rename = () => { if (!cur) return; const n = prompt("New name:", cur.name); if (n) api.renamePlaylist(cur.id, n).then(refresh).catch(err(ctx)); };
  const remove = () => { if (cur && confirm("Delete the playlist \"" + cur.name + "\"? Your music files are not touched.")) api.deletePlaylist(cur.id).then(() => { setSel(null); refresh(); }).catch(err(ctx)); };
  const importFile = async () => { const p = await pickPlaylistFile(); if (!p) return; api.importM3u8(p).then(([id, found, total]) => { setSel(id); refresh(); ctx.toast("Imported " + total + " entries; " + found + " found in your library." + (found < total ? " The rest are kept as file paths." : "")); }).catch(err(ctx)); };
  const exportFile = async () => { if (!cur) return; const p = await pickSavePlaylist(cur.name); if (!p) return; api.exportM3u8(cur.id, p).then((n) => ctx.toast("Saved " + n + " tracks to " + p)).catch(err(ctx)); };
  const reorder = (order: number[]) => { if (cur) api.reorderPlaylist(cur.id, order).then(refresh).catch(err(ctx)); };
  const indexOf = (trackIndex: number) => { let k = -1; for (let i = 0; i < items.length; i++) { if (items[i].track) k++; if (k === trackIndex) return i; } return -1; };
  const move = (i: number, d: -1 | 1) => reorder(moveItem(items.map((_, k) => k), i, i + d));
  return (
    <section className="view split">
      <div className="side-list glass static">
        <div className="row-btns pad"><button className="btn small" onClick={create}><Plus className="icon" />New</button><button className="btn small ghost" onClick={() => void importFile()}><Upload className="icon" />Import .m3u8</button></div>
        {lists.map((l) => <button key={l.id} className={"list-item static" + (l.id === sel ? " on" : "")} onClick={() => setSel(l.id)}><span className="ellipsis">{l.name}</span><span className="muted small">{l.count}</span></button>)}
        {!lists.length ? <p className="hint pad">No playlists yet.</p> : null}
      </div>
      <div className="split-main">
        {cur ? (
          <>
            <header className="view-head">
              <h1>{cur.name} <span className="muted small">{items.length} entries</span></h1>
              <div className="row-btns">
                <button className="btn small" disabled={!ids.length} onClick={() => ctx.play(ids, 0)}><Play className="icon" />Play</button>
                <button className="btn small ghost" onClick={() => void exportFile()}><Download className="icon" />Export .m3u8</button>
                <button className="btn small ghost" onClick={rename}><Pencil className="icon" />Rename</button>
                <button className="btn small ghost danger" onClick={remove}><Trash2 className="icon" />Delete</button>
              </div>
            </header>
            {items.some((i) => !i.track) ? (
              <details className="hint"><summary>{items.filter((i) => !i.track).length} entries are not in your library (kept as paths)</summary>
                <ul className="missing-list">{items.map((it, i) => it.track ? null : <li key={i}><code>{it.rawPath}</code> <button className="linkish" onClick={() => reorder(items.map((_, k) => k).filter((k) => k !== i))}>remove</button></li>)}</ul>
              </details>
            ) : null}
            <TrackTable source={src} playingId={ctx.playingId} onPlay={(i) => { const t = src.rowAt(i); const k = t ? ids.indexOf(t.id) : 0; ctx.play(ids, Math.max(0, k)); }}
              menu={rowMenu(ctx, [
                { label: "Move up", run: (_t, i) => move(indexOf(i), -1) },
                { label: "Move down", run: (_t, i) => move(indexOf(i), 1) },
                { label: "Remove from playlist", danger: true, run: (_t, i) => { const k = indexOf(i); reorder(items.map((_, x) => x).filter((x) => x !== k)); } },
              ])} empty={<p className="muted">Empty. Use "Add to playlist..." on any track.</p>} />
          </>
        ) : <div className="empty muted">Make a playlist or import a .m3u8 file.</div>}
      </div>
    </section>
  );
}

export function AddToPlaylistModal({ ctx, ids, onClose }: { ctx: ViewCtx; ids: number[]; onClose(): void }) {
  const [lists, setLists] = useState<PlaylistRow[]>([]);
  const [name, setName] = useState("");
  useEffect(() => { api.playlists().then(setLists).catch(err(ctx)); }, []);
  const done = (n: string) => { ctx.toast("Added " + ids.length + " track(s) to " + n); onClose(); };
  return (
    <Modal title={"Add " + ids.length + " track(s) to a playlist"} onClose={onClose}>
      <div className="form-col">
        {lists.map((l) => <button key={l.id} className="list-item static" onClick={() => api.addToPlaylist(l.id, ids).then(() => done(l.name)).catch(err(ctx))}><span>{l.name}</span><span className="muted small">{l.count}</span></button>)}
        <label>New playlist<div className="row-btns"><input type="text" value={name} placeholder="Name" onChange={(e) => setName(e.target.value)} />
          <button className="btn" disabled={!name.trim()} onClick={() => api.createPlaylist(name, ids).then(() => done(name)).catch(err(ctx))}><Plus className="icon" />Create</button></div></label>
      </div>
    </Modal>
  );
}

// ---------- Queue ----------
export function QueueView({ ctx }: { ctx: ViewCtx }) {
  const [q, setQ] = useState<Q | null>(null);
  const [tick, setTick] = useState(0);
  const refresh = () => setTick((x) => x + 1);
  useEffect(() => { api.queue().then(setQ).catch(err(ctx)); }, [tick, ctx.libVersion, ctx.playingId]);
  const items = q?.items ?? [];
  const nextRepeat: Record<RepeatMode, RepeatMode> = { off: "all", all: "one", one: "off" };
  const saveAs = () => { const n = prompt("Save the queue as a playlist named:", "Queue " + new Date().toLocaleDateString()); if (n) api.createPlaylist(n, items.filter((i) => i.track).map((i) => i.track!.id)).then(() => ctx.toast("Saved as " + n)).catch(err(ctx)); };
  return (
    <section className="view">
      <header className="view-head">
        <h1>Queue <span className="muted small">{items.length} tracks · {formatTime(items.reduce((s, i) => s + (i.track?.durationMs ?? 0), 0))}</span></h1>
        <div className="row-btns">
          <button className={"btn small ghost" + (q?.shuffle ? " on" : "")} aria-pressed={!!q?.shuffle} onClick={() => api.setShuffle(!q?.shuffle).then(refresh).catch(err(ctx))}><Shuffle className="icon" />Shuffle {q?.shuffle ? "on" : "off"}</button>
          <button className={"btn small ghost" + (q && q.repeat !== "off" ? " on" : "")} onClick={() => q && api.setRepeat(nextRepeat[q.repeat]).then(refresh).catch(err(ctx))}>{q?.repeat === "one" ? <Repeat1 className="icon" /> : <Repeat className="icon" />}Repeat {q?.repeat ?? "off"}</button>
          <button className="btn small ghost" disabled={!items.length} onClick={saveAs}><Save className="icon" />Save as playlist</button>
          <button className="btn small ghost danger" disabled={!items.length} onClick={() => api.queueClear().then(refresh).catch(err(ctx))}><Trash2 className="icon" />Clear</button>
        </div>
      </header>
      {!items.length ? <div className="empty muted">The queue is empty. Double-click any track to start.</div> : (
        <ol className="queue">
          {items.map((it, i) => (
            <li key={it.entry} className={"qrow" + (i === q?.cursor ? " playing" : "") + (q?.cursor != null && i < q.cursor ? " played" : "")} onDoubleClick={() => api.queueJump(it.entry).then(refresh).catch(err(ctx))}>
              <span className="muted small q-no">{i + 1}</span>
              <button className="row-play" title="Play" aria-label="Play" onClick={() => api.queueJump(it.entry).then(refresh).catch(err(ctx))}><Play className="icon" /></button>
              <span className="ellipsis">{it.track?.title ?? "(missing track)"}</span>
              <span className="ellipsis muted">{it.track?.artist}</span>
              <span className="muted">{formatTime(it.track?.durationMs)}</span>
              <span className="q-actions">
                <button className="icon-btn ghost tiny" title="Move up" aria-label="Move up" disabled={i === 0} onClick={() => api.queueMove(it.entry, i - 1).then(refresh).catch(err(ctx))}><ArrowUp className="icon" /></button>
                <button className="icon-btn ghost tiny" title="Move down" aria-label="Move down" disabled={i === items.length - 1} onClick={() => api.queueMove(it.entry, i + 1).then(refresh).catch(err(ctx))}><ArrowDown className="icon" /></button>
                <button className="icon-btn ghost tiny" title="Remove" aria-label="Remove" onClick={() => api.queueRemove(it.entry).then(refresh).catch(err(ctx))}><X className="icon" /></button>
              </span>
            </li>
          ))}
        </ol>
      )}
      <p className="hint">The queue and your place in it are saved, so TekMusic picks up where you left off.</p>
    </section>
  );
}
