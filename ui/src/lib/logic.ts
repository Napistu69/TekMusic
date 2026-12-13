// Pure helpers the views share (tested in logic.test.ts).
import type { EqSettings, Lyrics, TagData, TagEdit, TagField, TrackRow } from "./types";

export const EQ_BANDS_HZ = [31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
export const EQ_LABELS = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
export const EQ_Q = 1.41;

/** 3:07, 1:02:03 */
export function formatTime(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return "0:00";
  const s = Math.floor(ms / 1000);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
  return (h > 0 ? h + ":" + String(m).padStart(2, "0") : String(m)) + ":" + String(sec).padStart(2, "0");
}

/** "12 h 4 min" for library totals. */
export function formatLong(ms: number): string {
  const min = Math.round(ms / 60000);
  const d = Math.floor(min / 1440), h = Math.floor((min % 1440) / 60), m = min % 60;
  return [d ? d + " d" : "", h ? h + " h" : "", (m || (!d && !h)) ? m + " min" : ""].filter(Boolean).join(" ");
}

export function formatGain(db: number | null | undefined): string {
  if (db == null || !Number.isFinite(db)) return "-";
  return (db >= 0 ? "+" : "") + db.toFixed(2) + " dB";
}

export function qualityLabel(t: Pick<TrackRow, "codec" | "sampleRate" | "bitDepth" | "bitrateKbps" | "lossless">): string {
  const rate = t.sampleRate ? (t.sampleRate / 1000).toFixed(t.sampleRate % 1000 ? 1 : 0) + " kHz" : "";
  const detail = t.lossless ? [t.bitDepth ? t.bitDepth + "-bit" : "", rate] : [t.bitrateKbps ? t.bitrateKbps + " kbps" : "", rate];
  return [t.codec, ...detail].filter(Boolean).join(" · ");
}

/** Index of the line to highlight at a play position (same rule as lrc::line_at in Rust). */
export function lineAt(ly: Lyrics | null, posMs: number, userOffsetMs: number): number | null {
  if (!ly || !ly.synced) return null;
  const t = posMs + userOffsetMs;
  let best: number | null = null;
  for (let i = 0; i < ly.lines.length; i++) {
    const lt = ly.lines[i].timeMs;
    if (lt == null) continue;
    if (lt <= t) best = i; else break;
  }
  return best;
}

/** Word-level highlight inside the current line (enhanced LRC); -1 = none yet. */
export function wordAt(ly: Lyrics | null, line: number | null, posMs: number, userOffsetMs: number): number {
  if (!ly || line == null) return -1;
  const words = ly.lines[line]?.words ?? [];
  const t = posMs + userOffsetMs;
  let w = -1;
  for (let i = 0; i < words.length; i++) if (words[i].timeMs <= t) w = i;
  return w;
}

export const OFFSET_STEP_MS = 250;
export function nudgeOffset(cur: number, dir: -1 | 1, step = OFFSET_STEP_MS): number {
  return Math.max(-600000, Math.min(600000, cur + dir * step));
}

/** Peaking-filter response of one band in dB at frequency f (RBJ cookbook, same maths as eq.rs). */
export function bandResponseDb(f0: number, gainDb: number, f: number, rate = 48000, q = EQ_Q): number {
  if (gainDb === 0) return 0;
  const A = 10 ** (gainDb / 40), w0 = (2 * Math.PI * f0) / rate, alpha = Math.sin(w0) / (2 * q);
  const b0 = 1 + alpha * A, b1 = -2 * Math.cos(w0), b2 = 1 - alpha * A, a0 = 1 + alpha / A, a1 = -2 * Math.cos(w0), a2 = 1 - alpha / A;
  const w = (2 * Math.PI * f) / rate;
  const re = (c0: number, c1: number, c2: number) => c0 + c1 * Math.cos(-w) + c2 * Math.cos(-2 * w);
  const im = (c1: number, c2: number) => c1 * Math.sin(-w) + c2 * Math.sin(-2 * w);
  const num = Math.hypot(re(b0, b1, b2), im(b1, b2)), den = Math.hypot(re(a0, a1, a2), im(a1, a2));
  return 20 * Math.log10(num / den);
}

export function curveDb(bands: number[], f: number): number {
  return bands.reduce((s, g, i) => s + bandResponseDb(EQ_BANDS_HZ[i], g, f), 0);
}

/** Preamp actually applied: with auto-preamp, lowered by the curve's highest boost. */
export function effectivePreamp(eq: EqSettings): number {
  if (!eq.autoPreamp) return eq.preampDb;
  let peak = 0;
  for (let k = 0; k <= 240; k++) peak = Math.max(peak, curveDb(eq.bandsDb, 20 * 2 ** (k / 24)));
  return Math.min(eq.preampDb, eq.preampDb - peak);
}

/** SVG path for the EQ curve in a w x h box (+/-12 dB tall). */
export function curvePath(bands: number[], w: number, h: number): string {
  const pts: string[] = [];
  const lo = Math.log10(20), hi = Math.log10(20000);
  for (let i = 0; i <= 120; i++) {
    const f = 10 ** (lo + ((hi - lo) * i) / 120);
    const db = Math.max(-14, Math.min(14, curveDb(bands, f)));
    pts.push((i ? "L" : "M") + ((w * i) / 120).toFixed(1) + " " + (h / 2 - (db / 28) * h).toFixed(1));
  }
  return pts.join(" ");
}

export const TAG_FIELDS: { key: TagField; label: string; wide?: boolean }[] = [
  { key: "title", label: "Title", wide: true }, { key: "artist", label: "Artist" }, { key: "albumArtist", label: "Album artist" },
  { key: "album", label: "Album", wide: true }, { key: "year", label: "Year" }, { key: "trackNo", label: "Track" }, { key: "discNo", label: "Disc" },
  { key: "genre", label: "Genre" }, { key: "comment", label: "Comment", wide: true }, { key: "lyrics", label: "Lyrics (plain or LRC)", wide: true },
];

export function tagFormValues(t: TagData): Record<TagField, string> {
  const s = (v: string | number | null) => (v == null ? "" : String(v));
  return { title: s(t.title), artist: s(t.artist), album: s(t.album), albumArtist: s(t.albumArtist), genre: s(t.genre), year: s(t.year), trackNo: s(t.trackNo), discNo: s(t.discNo), comment: s(t.comment), lyrics: s(t.lyrics) };
}

/** Only the fields the user changed. "" clears a field, as the Rust TagEdit expects. */
export function tagDiff(before: Record<TagField, string>, after: Record<TagField, string>): TagEdit {
  const out: TagEdit = {};
  for (const k of Object.keys(after) as TagField[]) {
    const a = after[k].trim(), b = before[k].trim();
    if (a !== b) out[k] = a;
  }
  return out;
}

export function tagProblems(v: Record<TagField, string>): string[] {
  const p: string[] = [];
  if (v.year.trim() && !/^\d{1,4}$/.test(v.year.trim())) p.push("Year must be a number like 1997.");
  if (v.trackNo.trim() && !/^\d{1,4}(\/\d{1,4})?$/.test(v.trackNo.trim())) p.push("Track must be a number like 3 or 3/12.");
  if (v.discNo.trim() && !/^\d{1,3}(\/\d{1,3})?$/.test(v.discNo.trim())) p.push("Disc must be a number like 1 or 1/2.");
  return p;
}

/** Move one item in a list (for drag-and-drop in the queue and playlists). */
export function moveItem<T>(list: T[], from: number, to: number): T[] {
  const out = list.slice();
  if (from < 0 || from >= out.length) return out;
  const [x] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(out.length, to)), 0, x);
  return out;
}

/** Tracks the next page fetch needs, for the virtual list (pages of 'size'). */
export function pagesFor(start: number, end: number, size: number): number[] {
  if (end < start) return [];
  const out: number[] = [];
  for (let p = Math.floor(start / size); p <= Math.floor(end / size); p++) out.push(p);
  return out;
}

export function clampVolume(v: number): number {
  return Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0.8;
}
