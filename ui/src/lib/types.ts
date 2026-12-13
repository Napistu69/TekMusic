// Mirrors of the Rust types (serde camelCase) used by the window.

export type ThemeName = "ember" | "jungle" | "custom";
export type RgMode = "off" | "track" | "album" | "auto";
export type Repeat = "off" | "all" | "one";
export type TrackSort = "title" | "artist" | "album" | "added" | "duration" | "year" | "plays";
export type AlbumSort = "title" | "artist" | "year" | "added";

export interface TrackRow {
  id: number; path: string; relPath: string; rootId: number;
  title: string; artist: string; album: string; albumArtist: string; albumId: number | null; artistId: number | null;
  discNo: number; trackNo: number; year: number | null; genre: string | null; durationMs: number;
  codec: string; container: string; sampleRate: number | null; bitDepth: number | null; channels: number | null; bitrateKbps: number | null; lossless: boolean;
  rgTrackGain: number | null; rgTrackPeak: number | null; rgAlbumGain: number | null; rgAlbumPeak: number | null; rgSource: string | null;
  art: string | null; hasLrc: boolean; hasEmbeddedLyrics: boolean; playCount: number; lastPlayed: number | null; rating: number | null; missing: boolean; lyricsOffsetMs: number;
}
export interface AlbumRow { id: number; title: string; albumArtist: string; albumArtistId: number | null; year: number | null; trackCount: number; durationMs: number; art: string | null }
export interface ArtistRow { id: number; name: string; albumCount: number; trackCount: number }
export interface RootRow { id: number; path: string; enabled: boolean; lastScanAt: number | null; trackCount: number }
export interface PlaylistRow { id: number; name: string; count: number; updatedAt: number }
export interface PlaylistItem { pos: number; track: TrackRow | null; rawPath: string | null }
export interface FolderListing { rootId: number; prefix: string; dirs: string[]; tracks: TrackRow[] }
export interface LibraryStats { tracks: number; albums: number; artists: number; missing: number; durationMs: number; roots: number }

export interface EqSettings { enabled: boolean; preampDb: number; bandsDb: number[]; autoPreamp: boolean; preset: string }
export interface RgSettings { mode: RgMode; preampDb: number; untaggedDb: number; preventClipping: boolean }
export interface CustomColours { text: string | null; accent: string | null; background: string | null; button: string | null }
export interface Settings {
  theme: ThemeName; custom: CustomColours; fontFamily: string; fontSize: number; reduceGlass: boolean; density: "comfortable" | "compact";
  scanOnStart: boolean; artNames: string[];
  replayGain: RgSettings; resumeOnStart: boolean; volume: number; muted: boolean;
  eq: EqSettings;
  showLyrics: boolean; lyricsFontScale: number;
  backupBeforeWrite: boolean;
  closeToTray: boolean; mediaKeys: boolean; miniOnTop: boolean;
  networkHosts: string[]; updateCheck: boolean;
}

export interface PlayerStatus { playing: boolean; token: number | null; positionMs: number; durationMs: number | null; device: string; backend: string; sampleRate: number; channels: number; underruns: number; upcoming: number[]; eqEnabled: boolean }
export interface NowState { status: PlayerStatus; entry: number | null; track: TrackRow | null; shuffle: boolean; repeat: Repeat; volume: number; muted: boolean; queueLen: number; scanning: boolean }
export interface QueueEntry { entry: number; track: TrackRow | null }
export interface QueueView { items: QueueEntry[]; cursor: number | null; shuffle: boolean; repeat: Repeat }

export interface LyricWord { timeMs: number; text: string }
export interface LyricLine { timeMs: number | null; text: string; words: LyricWord[] }
export interface Lyrics { synced: boolean; lines: LyricLine[]; fileOffsetMs: number; title: string | null; artist: string | null; album: string | null; source: string }
export interface TrackLyrics { lyrics: Lyrics | null; offsetMs: number }

export interface GainInfo { trackGain: number | null; trackPeak: number | null; albumGain: number | null; albumPeak: number | null }
export interface TagData {
  title: string | null; artist: string | null; album: string | null; albumArtist: string | null; genre: string | null; year: number | null;
  trackNo: number | null; discNo: number | null; comment: string | null; compilation: boolean; gain: GainInfo; gainTag: string | null; lyrics: string | null;
  hasPicture: boolean; durationMs: number; sampleRate: number | null; bitDepth: number | null; channels: number | null; bitrateKbps: number | null;
  codec: string; container: string; lossless: boolean; gaplessDelay: number | null; gaplessPadding: number | null;
}
export interface TagView { trackId: number; path: string; tags: TagData; backupDefault: boolean }
export type TagField = "title" | "artist" | "album" | "albumArtist" | "genre" | "year" | "trackNo" | "discNo" | "comment" | "lyrics";
export type TagEdit = Partial<Record<TagField, string>>;

export interface EqPreset { name: string; builtin: boolean; preampDb: number; bandsDb: number[] }
export interface RgResult { path: string; trackId: number | null; lufs: number | null; gain: GainInfo; error: string | null }
export interface RgSummary { measured: number; failed: number; results: RgResult[] }
export interface Progress { busy: boolean; done: number; total: number }
export interface AppInfo { version: string; dataDir: string; portable: boolean; github: string; overseer: string; sqlite: string; audioBackend: string; mediaKeys: string }
export interface DiagnoseSummary { ok: boolean; passed: number; total: number; text: string }

export type UiEvent =
  | { type: "trackChanged"; entry: number; trackId: number }
  | { type: "queueEnded" }
  | { type: "playError"; message: string }
  | { type: "library" }
  | { type: "toast"; ok: boolean; text: string };

export type Action = "playPause" | "next" | "previous" | "stop";
