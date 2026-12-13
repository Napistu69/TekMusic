import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Disc3, Mic2 as ArtistIcon, Music2, Folder, ListMusic, ListOrdered, SlidersHorizontal, Gauge } from "lucide-react";
import { api, isDesktop, onUiEvent } from "./lib/api";
import type { AppInfo, EqSettings, LibraryStats, NowState, Settings } from "./lib/types";
import { applyTheme, normalizeSettings } from "./lib/theme";
import { formatLong } from "./lib/logic";
import type { ViewCtx } from "./lib/ctx";
import { TitleBar } from "./components/TitleBar";
import { PlayerBar } from "./components/PlayerBar";
import { AlbumsView, ArtistsView, FoldersView, SearchView, TracksView } from "./components/LibraryViews";
import { AddToPlaylistModal, PlaylistsView, QueueView } from "./components/PlaylistViews";
import { LyricsPane } from "./components/LyricsPane";
import { EqPanel } from "./components/EqPanel";
import { TagEditor } from "./components/TagEditor";
import { ReplayGainModal } from "./components/ReplayGainModal";
import { SettingsModal } from "./components/SettingsModal";
import { AboutModal } from "./components/AboutModal";
import { Toasts, type ToastMsg } from "./components/Toasts";

export const VIEWS = [
  { key: "albums", label: "Albums", icon: Disc3 },
  { key: "artists", label: "Artists", icon: ArtistIcon },
  { key: "tracks", label: "Tracks", icon: Music2 },
  { key: "folders", label: "Folders", icon: Folder },
  { key: "playlists", label: "Playlists", icon: ListMusic },
  { key: "queue", label: "Queue", icon: ListOrdered },
] as const;
type ViewKey = (typeof VIEWS)[number]["key"];

export default function App() {
  const [settings, setSettings] = useState<Settings>(normalizeSettings(null));
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [now, setNow] = useState<NowState | null>(null);
  const [stats, setStats] = useState<LibraryStats | null>(null);
  const [view, setView] = useState<ViewKey>("albums");
  const [query, setQuery] = useState("");
  const [libVersion, setLibVersion] = useState(0);
  const [toasts, setToasts] = useState<ToastMsg[]>([]);
  const [modal, setModal] = useState<null | "settings" | "about" | "eq">(null);
  const [tagTrack, setTagTrack] = useState<number | null>(null);
  const [plIds, setPlIds] = useState<number[] | null>(null);
  const [rgIds, setRgIds] = useState<number[] | null | undefined>(undefined);
  const nextId = useRef(1);

  const toast = useCallback((text: string, tone: "info" | "error" = "info") => {
    const id = nextId.current++;
    setToasts((t) => [...t.slice(-3), { id, text, tone }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), tone === "error" ? 9000 : 4500);
  }, []);

  useEffect(() => { applyTheme(settings); }, [settings]);
  useEffect(() => {
    if (!isDesktop) return;
    api.getSettings().then((s) => setSettings(normalizeSettings(s))).catch((e) => toast(String(e), "error"));
    api.appInfo().then(setInfo).catch(() => {});
  }, []);
  useEffect(() => {
    if (!isDesktop) return;
    const t = setInterval(() => api.now().then(setNow).catch(() => {}), 250);
    return () => clearInterval(t);
  }, []);
  useEffect(() => { if (isDesktop) api.stats().then(setStats).catch(() => {}); }, [libVersion]);
  useEffect(() => {
    const off = onUiEvent((e) => {
      if (e.type === "library") setLibVersion((v) => v + 1);
      else if (e.type === "toast") toast(e.text, e.ok ? "info" : "error");
      else if (e.type === "playError") toast(e.message, "error");
    });
    return () => { void off.then((f) => f()); };
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") { e.preventDefault(); document.getElementById("search")?.focus(); return; }
      if (typing || modal) return;
      if (e.key === " ") { e.preventDefault(); act("playPause"); }
      else if (e.ctrlKey && e.key === "ArrowRight") act("next");
      else if (e.ctrlKey && e.key === "ArrowLeft") act("previous");
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [modal]);

  const saveSettings = (s: Settings) => {
    const n = normalizeSettings(s);
    setSettings(n);
    if (isDesktop) api.saveSettings(n).then((x) => setSettings(normalizeSettings(x))).catch((e) => toast(String(e), "error"));
  };
  const setEq = (eq: EqSettings) => {
    setSettings((s) => ({ ...s, eq }));
    if (isDesktop) api.setEq(eq).catch((e) => toast(String(e), "error"));
  };
  const act = (a: "playPause" | "next" | "previous") => { api.action(a).catch((e) => toast(String(e), "error")); };
  const closeWindow = () => { if (isDesktop) void import("@tauri-apps/api/window").then(({ getCurrentWindow }) => getCurrentWindow().close()); };

  const ctx: ViewCtx = useMemo(() => ({
    playingId: now?.track?.id ?? null,
    libVersion,
    toast,
    play: (ids, start) => { api.playTracks(ids, start).catch((e) => toast(String(e), "error")); },
    enqueue: (ids, next) => { api.enqueue(ids, next).then(() => toast(next ? "Plays next" : "Added to the queue")).catch((e) => toast(String(e), "error")); },
    editTags: (id) => setTagTrack(id),
    addToPlaylist: (ids) => setPlIds(ids),
    measureLoudness: (ids) => setRgIds(ids),
  }), [now?.track?.id, libVersion, toast]);

  const lyricsOn = settings.showLyrics;
  const nowLabel = now?.track ? now.track.artist + " - " + now.track.title : "";
  return (
    <div className="app">
      <TitleBar query={query} onQuery={setQuery} nowLabel={nowLabel} a={{ onMini: () => api.toggleMini().catch((e) => toast(String(e), "error")), onSettings: () => setModal("settings"), onAbout: () => setModal("about"), onClose: closeWindow }} />
      {!isDesktop ? <div className="preview-note">Window preview: run the TekMusic desktop app to play music.</div> : null}
      <div className="shell">
        <nav className="sidebar glass" aria-label="Library">
          {VIEWS.map((v) => (
            <button key={v.key} className={"nav-item" + (view === v.key && !query ? " on" : "")} onClick={() => { setView(v.key); setQuery(""); }}>
              <v.icon className="icon" />{v.label}{v.key === "queue" && now?.queueLen ? <span className="muted small nav-count">{now.queueLen}</span> : null}
            </button>
          ))}
          <div className="nav-sep" />
          <button className="nav-item" onClick={() => setModal("eq")}><SlidersHorizontal className="icon" />Equalizer{settings.eq.enabled ? <span className="dot" /> : null}</button>
          <button className="nav-item" onClick={() => setRgIds(null)}><Gauge className="icon" />ReplayGain</button>
          <div className="grow" />
          {stats ? <p className="hint pad small">{stats.tracks.toLocaleString()} tracks · {stats.albums.toLocaleString()} albums<br />{formatLong(stats.durationMs)}{now?.scanning ? " · scanning..." : ""}</p> : null}
        </nav>
        <main className="main glass">
          {query.trim() ? <SearchView ctx={ctx} query={query} /> :
            view === "albums" ? <AlbumsView ctx={ctx} /> :
            view === "artists" ? <ArtistsView ctx={ctx} /> :
            view === "tracks" ? <TracksView ctx={ctx} /> :
            view === "folders" ? <FoldersView ctx={ctx} /> :
            view === "playlists" ? <PlaylistsView ctx={ctx} /> : <QueueView ctx={ctx} />}
        </main>
        {lyricsOn ? <LyricsPane track={now?.track ?? null} positionMs={now?.status.positionMs ?? 0} scale={settings.lyricsFontScale} onClose={() => saveSettings({ ...settings, showLyrics: false })} toast={toast} /> : null}
      </div>
      <PlayerBar now={now} onAct={act} onOpenEq={() => setModal("eq")} lyricsOn={lyricsOn} onToggleLyrics={() => saveSettings({ ...settings, showLyrics: !lyricsOn })} onQueue={() => { setView("queue"); setQuery(""); }} toast={toast} />
      {modal === "settings" ? <SettingsModal s={settings} info={info} onChange={saveSettings} onClose={() => setModal(null)} onOpenEq={() => setModal("eq")} onOpenRg={() => { setModal(null); setRgIds(null); }} toast={toast} libVersion={libVersion} /> : null}
      {modal === "about" ? <AboutModal info={info} updateCheck={settings.updateCheck} onClose={() => setModal(null)} toast={toast} /> : null}
      {modal === "eq" ? <EqPanel eq={settings.eq} onChange={setEq} onClose={() => setModal(null)} toast={toast} /> : null}
      {tagTrack != null ? <TagEditor trackId={tagTrack} onClose={() => setTagTrack(null)} onSaved={() => setLibVersion((v) => v + 1)} toast={toast} /> : null}
      {plIds ? <AddToPlaylistModal ctx={ctx} ids={plIds} onClose={() => setPlIds(null)} /> : null}
      {rgIds !== undefined ? <ReplayGainModal ids={rgIds} onClose={() => { setRgIds(undefined); setLibVersion((v) => v + 1); }} toast={toast} /> : null}
      <Toasts items={toasts} onDismiss={(id) => setToasts((t) => t.filter((x) => x.id !== id))} />
    </div>
  );
}
