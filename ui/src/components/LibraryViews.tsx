import { useEffect, useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowLeft, Folder, ListPlus, Play, Shuffle, FolderPlus } from "lucide-react";
import { api, pickFolder } from "../lib/api";
import type { AlbumRow, AlbumSort, ArtistRow, FolderListing, RootRow, TrackRow, TrackSort } from "../lib/types";
import { formatLong, formatTime } from "../lib/logic";
import { rowMenu, type ViewCtx } from "../lib/ctx";
import { Art } from "./Art";
import { TrackTable, staticSource, usePagedTracks } from "./TrackTable";

const err = (ctx: ViewCtx) => (e: unknown) => ctx.toast(String(e), "error");

export function EmptyLibrary({ ctx }: { ctx: ViewCtx }) {
  const add = async () => { const p = await pickFolder(); if (p) api.addRoot(p).then(() => ctx.toast("Added. Scanning...")).catch(err(ctx)); };
  return (
    <div className="empty">
      <p>Your library is empty.</p>
      <button className="btn" onClick={() => void add()}><FolderPlus className="icon" />Add a music folder</button>
      <p className="hint">TekMusic only reads your files. Tags are changed only when you press Save in the tag editor.</p>
    </div>
  );
}

// ---------- Tracks (all, virtualized + paged) ----------
const TRACK_SORTS: { key: TrackSort; label: string }[] = [
  { key: "artist", label: "Artist" }, { key: "album", label: "Album" }, { key: "title", label: "Title" }, { key: "added", label: "Recently added" },
  { key: "plays", label: "Most played" }, { key: "year", label: "Year" }, { key: "duration", label: "Length" },
];

export function TracksView({ ctx }: { ctx: ViewCtx }) {
  const [sort, setSort] = useState<TrackSort>("artist");
  const [total, setTotal] = useState(0);
  useEffect(() => { api.countTracks().then(setTotal).catch(err(ctx)); }, [ctx.libVersion]);
  const desc = sort === "added" || sort === "plays";
  const key = sort + ":" + ctx.libVersion;
  const source = usePagedTracks(total, (o, l) => api.listTracks(sort, desc, o, l), key);
  const playAt = async (i: number) => { const ids = await api.allTrackIds(sort); ctx.play(desc ? ids.slice().reverse() : ids, i); };
  return (
    <section className="view">
      <header className="view-head">
        <h1>Tracks <span className="muted small">{total.toLocaleString()}</span></h1>
        <div className="row-btns">
          <select value={sort} onChange={(e) => setSort(e.target.value as TrackSort)} aria-label="Sort tracks">{TRACK_SORTS.map((s) => <option key={s.key} value={s.key}>{s.label}</option>)}</select>
          <button className="btn small" disabled={!total} onClick={() => void playAt(0).catch(err(ctx))}><Play className="icon" />Play all</button>
          <button className="btn small ghost" disabled={!total} onClick={() => { api.setShuffle(true).then(() => playAt(0)).catch(err(ctx)); }}><Shuffle className="icon" />Shuffle</button>
        </div>
      </header>
      <TrackTable source={source} playingId={ctx.playingId} onPlay={(i) => void playAt(i).catch(err(ctx))} menu={rowMenu(ctx)} empty={<EmptyLibrary ctx={ctx} />} />
    </section>
  );
}

// ---------- Search ----------
export function SearchView({ ctx, query }: { ctx: ViewCtx; query: string }) {
  const [rows, setRows] = useState<TrackRow[]>([]);
  const [ms, setMs] = useState<number | null>(null);
  useEffect(() => {
    let alive = true;
    const t = setTimeout(() => {
      const t0 = performance.now();
      api.search(query, 500).then((r) => { if (alive) { setRows(r); setMs(performance.now() - t0); } }).catch(err(ctx));
    }, 60);
    return () => { alive = false; clearTimeout(t); };
  }, [query, ctx.libVersion]);
  const src = useMemo(() => staticSource(rows), [rows]);
  return (
    <section className="view">
      <header className="view-head"><h1>Search <span className="muted small">"{query}": {rows.length}{rows.length === 500 ? "+" : ""} found{ms != null ? " in " + Math.round(ms) + " ms" : ""}</span></h1>
        <div className="row-btns"><button className="btn small" disabled={!rows.length} onClick={() => ctx.play(rows.map((r) => r.id), 0)}><Play className="icon" />Play these</button></div></header>
      <TrackTable source={src} playingId={ctx.playingId} onPlay={(i) => ctx.play(rows.map((r) => r.id), i)} menu={rowMenu(ctx)} empty={<p className="muted">Nothing matches. Try fewer or shorter words; accents do not matter.</p>} />
    </section>
  );
}

// ---------- Albums (virtualized grid) ----------
export function AlbumsView({ ctx }: { ctx: ViewCtx }) {
  const [sort, setSort] = useState<AlbumSort>("artist");
  const [albums, setAlbums] = useState<AlbumRow[]>([]);
  const [open, setOpen] = useState<AlbumRow | null>(null);
  const [width, setWidth] = useState(800);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let alive = true;
    (async () => {
      const all: AlbumRow[] = [];
      for (let off = 0; ; off += 2000) {
        const page = await api.listAlbums(sort, off, 2000);
        all.push(...page);
        if (page.length < 2000) break;
      }
      if (alive) setAlbums(all);
    })().catch(err(ctx));
    return () => { alive = false; };
  }, [sort, ctx.libVersion]);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setWidth(el.clientWidth));
    ro.observe(el);
    return () => ro.disconnect();
  }, [open]);
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize || "14");
  const cell = Math.round(rem * 12);
  const cols = Math.max(1, Math.floor((width - 8) / cell));
  const rows = Math.ceil(albums.length / cols);
  const v = useVirtualizer({ count: rows, getScrollElement: () => ref.current, estimateSize: () => cell + rem * 3.2, overscan: 3 });
  if (open) return <AlbumDetail ctx={ctx} album={open} onBack={() => setOpen(null)} />;
  return (
    <section className="view">
      <header className="view-head">
        <h1>Albums <span className="muted small">{albums.length.toLocaleString()}</span></h1>
        <select value={sort} onChange={(e) => setSort(e.target.value as AlbumSort)} aria-label="Sort albums">
          <option value="artist">Artist</option><option value="title">Title</option><option value="year">Year</option><option value="added">Recently added</option>
        </select>
      </header>
      {albums.length === 0 ? <EmptyLibrary ctx={ctx} /> : (
        <div ref={ref} className="grid-scroll">
          <div style={{ height: v.getTotalSize(), position: "relative" }}>
            {v.getVirtualItems().map((r) => (
              <div key={r.key} className="album-row" style={{ position: "absolute", top: 0, left: 0, right: 0, transform: "translateY(" + r.start + "px)", gridTemplateColumns: "repeat(" + cols + ", 1fr)" }}>
                {albums.slice(r.index * cols, r.index * cols + cols).map((a) => (
                  <button key={a.id} className="album-card" onClick={() => setOpen(a)} title={a.albumArtist + " - " + a.title}>
                    <Art hash={a.art} size={256} className="album-art" />
                    <span className="ellipsis album-title">{a.title || "Unknown album"}</span>
                    <span className="ellipsis muted small">{a.albumArtist || "Unknown artist"}{a.year ? " · " + a.year : ""}</span>
                  </button>
                ))}
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}

function AlbumDetail({ ctx, album, onBack }: { ctx: ViewCtx; album: AlbumRow; onBack(): void }) {
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  useEffect(() => { api.albumTracks(album.id).then(setTracks).catch(err(ctx)); }, [album.id, ctx.libVersion]);
  const ids = tracks.map((t) => t.id);
  const src = useMemo(() => staticSource(tracks), [tracks]);
  return (
    <section className="view">
      <header className="album-head">
        <button className="icon-btn" onClick={onBack} aria-label="Back to albums" title="Back"><ArrowLeft className="icon" /></button>
        <Art hash={album.art} size={256} className="album-hero" />
        <div className="album-meta">
          <h1>{album.title || "Unknown album"}</h1>
          <span className="muted">{album.albumArtist}{album.year ? " · " + album.year : ""} · {tracks.length} tracks · {formatLong(album.durationMs)}</span>
          <div className="row-btns">
            <button className="btn" onClick={() => ctx.play(ids, 0)}><Play className="icon" />Play</button>
            <button className="btn ghost" onClick={() => ctx.enqueue(ids, false)}><ListPlus className="icon" />Add to queue</button>
            <button className="btn ghost" onClick={() => ctx.addToPlaylist(ids)}>Add to playlist</button>
            <button className="btn ghost" onClick={() => ctx.measureLoudness(ids)}>Measure loudness</button>
          </div>
        </div>
      </header>
      <TrackTable source={src} playingId={ctx.playingId} onPlay={(i) => ctx.play(ids, i)} menu={rowMenu(ctx)} showAlbum={false} showNo />
    </section>
  );
}

// ---------- Artists ----------
export function ArtistsView({ ctx }: { ctx: ViewCtx }) {
  const [artists, setArtists] = useState<ArtistRow[]>([]);
  const [sel, setSel] = useState<ArtistRow | null>(null);
  const [tracks, setTracks] = useState<TrackRow[]>([]);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    (async () => {
      const all: ArtistRow[] = [];
      for (let off = 0; ; off += 5000) { const p = await api.listArtists(off, 5000); all.push(...p); if (p.length < 5000) break; }
      setArtists(all);
    })().catch(err(ctx));
  }, [ctx.libVersion]);
  useEffect(() => { if (sel) api.artistTracks(sel.id).then(setTracks).catch(err(ctx)); else setTracks([]); }, [sel, ctx.libVersion]);
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize || "14");
  const v = useVirtualizer({ count: artists.length, getScrollElement: () => ref.current, estimateSize: () => rem * 2.6, overscan: 10 });
  const ids = tracks.map((t) => t.id);
  const src = useMemo(() => staticSource(tracks), [tracks]);
  if (artists.length === 0) return <section className="view"><header className="view-head"><h1>Artists</h1></header><EmptyLibrary ctx={ctx} /></section>;
  return (
    <section className="view split">
      <div ref={ref} className="side-list glass">
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((it) => { const a = artists[it.index]; return (
            <button key={it.key} className={"list-item" + (sel?.id === a.id ? " on" : "")} style={{ position: "absolute", top: 0, left: 0, right: 0, height: it.size, transform: "translateY(" + it.start + "px)" }} onClick={() => setSel(a)}>
              <span className="ellipsis">{a.name || "Unknown artist"}</span><span className="muted small">{a.trackCount}</span>
            </button>); })}
        </div>
      </div>
      <div className="split-main">
        {sel ? (
          <>
            <header className="view-head"><h1>{sel.name || "Unknown artist"} <span className="muted small">{sel.albumCount} albums · {sel.trackCount} tracks</span></h1>
              <div className="row-btns"><button className="btn small" onClick={() => ctx.play(ids, 0)}><Play className="icon" />Play</button><button className="btn small ghost" onClick={() => ctx.enqueue(ids, false)}><ListPlus className="icon" />Add to queue</button></div></header>
            <TrackTable source={src} playingId={ctx.playingId} onPlay={(i) => ctx.play(ids, i)} menu={rowMenu(ctx)} />
          </>
        ) : <div className="empty muted">Pick an artist.</div>}
      </div>
    </section>
  );
}

// ---------- Folders ----------
export function FoldersView({ ctx }: { ctx: ViewCtx }) {
  const [roots, setRoots] = useState<RootRow[]>([]);
  const [root, setRoot] = useState<number | null>(null);
  const [prefix, setPrefix] = useState("");
  const [listing, setListing] = useState<FolderListing | null>(null);
  useEffect(() => { api.roots().then((r) => { setRoots(r); if (r.length && (root == null || !r.some((x) => x.id === root))) setRoot(r[0].id); }).catch(err(ctx)); }, [ctx.libVersion]);
  useEffect(() => { if (root != null) api.listFolder(root, prefix).then(setListing).catch(err(ctx)); }, [root, prefix, ctx.libVersion]);
  const tracks = listing?.tracks ?? [];
  const ids = tracks.map((t) => t.id);
  const src = useMemo(() => staticSource(tracks), [tracks]);
  const crumbs = prefix ? prefix.split("/") : [];
  if (!roots.length) return <section className="view"><header className="view-head"><h1>Folders</h1></header><EmptyLibrary ctx={ctx} /></section>;
  return (
    <section className="view">
      <header className="view-head">
        <h1>Folders</h1>
        <select value={root ?? ""} onChange={(e) => { setRoot(Number(e.target.value)); setPrefix(""); }} aria-label="Library folder">
          {roots.map((r) => <option key={r.id} value={r.id}>{r.path}</option>)}
        </select>
      </header>
      <nav className="crumbs">
        <button className="linkish" onClick={() => setPrefix("")}>Top</button>
        {crumbs.map((c, i) => <span key={i}> / <button className="linkish" onClick={() => setPrefix(crumbs.slice(0, i + 1).join("/"))}>{c}</button></span>)}
      </nav>
      <div className="dirs">
        {(listing?.dirs ?? []).map((d) => <button key={d} className="dir glass" onClick={() => setPrefix(prefix ? prefix + "/" + d : d)}><Folder className="icon" /><span className="ellipsis">{d}</span></button>)}
      </div>
      {tracks.length ? (
        <>
          <div className="row-btns"><button className="btn small" onClick={() => ctx.play(ids, 0)}><Play className="icon" />Play folder</button><button className="btn small ghost" onClick={() => ctx.enqueue(ids, false)}><ListPlus className="icon" />Add to queue</button></div>
          <TrackTable source={src} playingId={ctx.playingId} onPlay={(i) => ctx.play(ids, i)} menu={rowMenu(ctx)} />
        </>
      ) : null}
    </section>
  );
}

export { formatTime };
