// Typed wrappers round the Rust commands in src-tauri/src/lib.rs, plus the file dialogs.
import type {
  Action, AlbumRow, AlbumSort, AppInfo, ArtistRow, DiagnoseSummary, EqPreset, EqSettings, FolderListing, LibraryStats, NowState, PlaylistItem, PlaylistRow,
  Progress, QueueView, Repeat, RgSummary, RootRow, Settings, TagEdit, TagView, TrackLyrics, TrackRow, TrackSort, UiEvent,
} from "./types";

export const isDesktop = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
export const VERSION = "0.1.2";
export const LINKS = { github: "https://github.com/Napistu69/TekMusic", overseer: "https://overseer.ae" } as const;
export const AUDIO_EXTS = ["flac", "mp3", "ogg", "oga", "opus", "wav", "aif", "aiff", "m4a", "mp4", "aac", "caf"];

/** Every Rust command the window calls. A Rust test checks each one is registered in lib.rs. */
export const COMMANDS = [
  "get_app_info", "get_settings", "save_settings", "library_stats", "list_roots", "add_root", "remove_root", "rescan",
  "search", "count_tracks", "list_tracks", "all_track_ids", "list_albums", "album_tracks", "list_artists", "artist_tracks",
  "list_folder", "set_rating", "play_tracks", "enqueue", "queue_view", "queue_jump", "queue_remove", "queue_move", "queue_clear",
  "set_shuffle", "set_repeat", "player_action", "seek", "set_volume", "now_playing", "set_eq", "eq_presets", "save_eq_preset",
  "delete_eq_preset", "get_lyrics", "set_lyrics_offset", "read_tags", "write_tags", "rg_scan", "rg_progress", "rg_write_tags",
  "list_playlists", "playlist_items", "create_playlist", "rename_playlist", "delete_playlist", "add_to_playlist",
  "reorder_playlist", "import_m3u8", "export_m3u8", "diagnose_summary", "open_external_url", "toggle_mini", "show_main",
] as const;
export type Command = (typeof COMMANDS)[number];

async function call<T>(cmd: Command, args?: Record<string, unknown>): Promise<T> {
  if (!isDesktop) throw new Error("This is the TekMusic window preview. Run the TekMusic desktop app to play music.");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<T>(cmd, args);
}

/** Album art from the local cache (WebP thumbnails). Works only inside the desktop app. */
export function artUrl(hash: string | null | undefined, size: number): string | null {
  if (!hash || !isDesktop) return null;
  const windows = typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
  return (windows ? "http://tekart.localhost/" : "tekart://localhost/") + hash + "/" + size;
}

export const api = {
  appInfo: () => call<AppInfo>("get_app_info"),
  getSettings: () => call<Settings>("get_settings"),
  saveSettings: (settings: Settings) => call<Settings>("save_settings", { settings }),
  stats: () => call<LibraryStats>("library_stats"),
  roots: () => call<RootRow[]>("list_roots"),
  addRoot: (path: string) => call<number>("add_root", { path }),
  removeRoot: (id: number) => call<void>("remove_root", { id }),
  rescan: () => call<void>("rescan"),
  search: (query: string, limit = 200) => call<TrackRow[]>("search", { query, limit }),
  countTracks: () => call<number>("count_tracks"),
  listTracks: (sort: TrackSort, desc: boolean, offset: number, limit: number) => call<TrackRow[]>("list_tracks", { sort, desc, offset, limit }),
  allTrackIds: (sort: TrackSort) => call<number[]>("all_track_ids", { sort }),
  listAlbums: (sort: AlbumSort, offset: number, limit: number) => call<AlbumRow[]>("list_albums", { sort, offset, limit }),
  albumTracks: (id: number) => call<TrackRow[]>("album_tracks", { id }),
  listArtists: (offset: number, limit: number) => call<ArtistRow[]>("list_artists", { offset, limit }),
  artistTracks: (id: number) => call<TrackRow[]>("artist_tracks", { id }),
  listFolder: (rootId: number, prefix: string) => call<FolderListing>("list_folder", { rootId, prefix }),
  setRating: (id: number, rating: number | null) => call<void>("set_rating", { id, rating }),
  playTracks: (ids: number[], start = 0) => call<void>("play_tracks", { ids, start }),
  enqueue: (ids: number[], next = false) => call<void>("enqueue", { ids, next }),
  queue: () => call<QueueView>("queue_view"),
  queueJump: (entry: number) => call<void>("queue_jump", { entry }),
  queueRemove: (entry: number) => call<void>("queue_remove", { entry }),
  queueMove: (entry: number, to: number) => call<void>("queue_move", { entry, to }),
  queueClear: () => call<void>("queue_clear"),
  setShuffle: (on: boolean) => call<void>("set_shuffle", { on }),
  setRepeat: (repeat: Repeat) => call<void>("set_repeat", { repeat }),
  action: (action: Action) => call<string>("player_action", { action }),
  seek: (ms: number) => call<void>("seek", { ms: Math.max(0, Math.round(ms)) }),
  setVolume: (volume: number, muted: boolean) => call<void>("set_volume", { volume, muted }),
  now: () => call<NowState>("now_playing"),
  setEq: (eq: EqSettings) => call<EqSettings>("set_eq", { eq }),
  eqPresets: () => call<EqPreset[]>("eq_presets"),
  saveEqPreset: (name: string, preampDb: number, bandsDb: number[]) => call<void>("save_eq_preset", { name, preampDb, bandsDb }),
  deleteEqPreset: (name: string) => call<void>("delete_eq_preset", { name }),
  lyrics: (trackId: number) => call<TrackLyrics>("get_lyrics", { trackId }),
  setLyricsOffset: (trackId: number, ms: number) => call<void>("set_lyrics_offset", { trackId, ms }),
  readTags: (trackId: number) => call<TagView>("read_tags", { trackId }),
  writeTags: (trackId: number, edit: TagEdit, backup: boolean) => call<TrackRow>("write_tags", { trackId, edit, backup }),
  rgScan: (ids: number[] | null) => call<RgSummary>("rg_scan", { ids }),
  rgProgress: () => call<Progress>("rg_progress"),
  rgWriteTags: (backup: boolean) => call<[number, string[]]>("rg_write_tags", { backup }),
  playlists: () => call<PlaylistRow[]>("list_playlists"),
  playlistItems: (id: number) => call<PlaylistItem[]>("playlist_items", { id }),
  createPlaylist: (name: string, trackIds: number[] = []) => call<number>("create_playlist", { name, trackIds }),
  renamePlaylist: (id: number, name: string) => call<void>("rename_playlist", { id, name }),
  deletePlaylist: (id: number) => call<void>("delete_playlist", { id }),
  addToPlaylist: (id: number, trackIds: number[]) => call<void>("add_to_playlist", { id, trackIds }),
  reorderPlaylist: (id: number, order: number[]) => call<void>("reorder_playlist", { id, order }),
  importM3u8: (path: string) => call<[number, number, number]>("import_m3u8", { path }),
  exportM3u8: (id: number, path: string) => call<number>("export_m3u8", { id, path }),
  diagnose: () => call<DiagnoseSummary>("diagnose_summary"),
  openUrl: (url: string) => call<void>("open_external_url", { url }),
  toggleMini: () => call<void>("toggle_mini"),
  showMain: () => call<void>("show_main"),
};

export async function onUiEvent(f: (e: UiEvent) => void): Promise<() => void> {
  if (!isDesktop) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<UiEvent>("tekmusic://event", (e) => f(e.payload));
}

export async function onSettings(f: (s: Settings) => void): Promise<() => void> {
  if (!isDesktop) return () => {};
  const { listen } = await import("@tauri-apps/api/event");
  return listen<Settings>("tekmusic://settings", (e) => f(e.payload));
}

export async function pickFolder(): Promise<string | null> {
  if (!isDesktop) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, multiple: false, title: "Add a music folder" });
  return typeof r === "string" ? r : null;
}

export async function pickPlaylistFile(): Promise<string | null> {
  if (!isDesktop) return null;
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, title: "Import a playlist", filters: [{ name: "Playlists", extensions: ["m3u8", "m3u"] }] });
  return typeof r === "string" ? r : null;
}

export async function pickSavePlaylist(name: string): Promise<string | null> {
  if (!isDesktop) return null;
  const { save } = await import("@tauri-apps/plugin-dialog");
  const r = await save({ title: "Export playlist", defaultPath: safeFileName(name) + ".m3u8", filters: [{ name: "UTF-8 playlist", extensions: ["m3u8"] }] });
  return typeof r === "string" ? (r.toLowerCase().endsWith(".m3u8") ? r : r + ".m3u8") : null;
}

export function safeFileName(name: string): string {
  const s = name.replace(/[<>:"/\\|?*\u0000-\u001f]/g, "_").replace(/[. ]+$/, "").trim();
  return s || "playlist";
}
