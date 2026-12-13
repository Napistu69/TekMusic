import type { TrackRow } from "./types";
import type { RowMenuItem } from "../components/TrackTable";

/** What every view can ask the app to do. */
export interface ViewCtx {
  playingId: number | null;
  libVersion: number;
  toast(text: string, tone?: "info" | "error"): void;
  play(ids: number[], start: number): void;
  enqueue(ids: number[], next: boolean): void;
  editTags(trackId: number): void;
  addToPlaylist(ids: number[]): void;
  measureLoudness(ids: number[]): void;
}

export function rowMenu(ctx: ViewCtx, extra: RowMenuItem[] = []): RowMenuItem[] {
  return [
    { label: "Play next", run: (t: TrackRow) => ctx.enqueue([t.id], true) },
    { label: "Add to queue", run: (t: TrackRow) => ctx.enqueue([t.id], false) },
    { label: "Add to playlist...", run: (t: TrackRow) => ctx.addToPlaylist([t.id]) },
    { label: "Edit tags...", run: (t: TrackRow) => ctx.editTags(t.id) },
    { label: "Measure loudness (ReplayGain)", run: (t: TrackRow) => ctx.measureLoudness([t.id]) },
    ...extra,
  ];
}
