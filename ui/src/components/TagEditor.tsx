import { useEffect, useState } from "react";
import { Save } from "lucide-react";
import { Modal } from "./Modal";
import { api } from "../lib/api";
import type { TagField, TagView, TrackRow } from "../lib/types";
import { TAG_FIELDS, formatGain, formatTime, tagDiff, tagFormValues, tagProblems } from "../lib/logic";

/** Edits a song's tags. Nothing is written until you press Save. */
export function TagEditor({ trackId, onClose, onSaved, toast }: { trackId: number; onClose(): void; onSaved(t: TrackRow): void; toast(t: string, tone?: "info" | "error"): void }) {
  const [view, setView] = useState<TagView | null>(null);
  const [before, setBefore] = useState<Record<TagField, string> | null>(null);
  const [vals, setVals] = useState<Record<TagField, string> | null>(null);
  const [backup, setBackup] = useState(true);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    api.readTags(trackId).then((v) => { setView(v); const f = tagFormValues(v.tags); setBefore(f); setVals(f); setBackup(v.backupDefault); }).catch((e) => toast(String(e), "error"));
  }, [trackId]);
  if (!view || !vals || !before) return <Modal title="Edit tags" onClose={onClose}><p className="muted">Reading tags...</p></Modal>;
  const edit = tagDiff(before, vals);
  const changed = Object.keys(edit).length;
  const problems = tagProblems(vals);
  const save = () => {
    setBusy(true);
    api.writeTags(trackId, edit, backup).then((t) => { toast("Saved tags to " + view.path.split(/[\\/]/).pop()); onSaved(t); onClose(); }).catch((e) => toast(String(e), "error")).finally(() => setBusy(false));
  };
  const t = view.tags;
  return (
    <Modal title="Edit tags" onClose={onClose} wide>
      <p className="hint"><code>{view.path}</code></p>
      <div className="tag-grid">
        {TAG_FIELDS.map((f) => (
          <label key={f.key} className={f.wide ? "wide" : ""}>{f.label}
            {f.key === "lyrics" || f.key === "comment"
              ? <textarea rows={f.key === "lyrics" ? 5 : 2} value={vals[f.key]} onChange={(e) => setVals({ ...vals, [f.key]: e.target.value })} />
              : <input type="text" value={vals[f.key]} onChange={(e) => setVals({ ...vals, [f.key]: e.target.value })} />}
          </label>
        ))}
      </div>
      <p className="hint">{t.codec} in {t.container} · {formatTime(t.durationMs)}{t.sampleRate ? " · " + t.sampleRate + " Hz" : ""}{t.bitDepth ? " · " + t.bitDepth + "-bit" : ""}{t.bitrateKbps ? " · " + t.bitrateKbps + " kbps" : ""}
        {t.gainTag ? " · ReplayGain track " + formatGain(t.gain.trackGain) + ", album " + formatGain(t.gain.albumGain) : ""}{t.hasPicture ? " · has cover art" : ""}</p>
      {problems.map((p) => <p key={p} className="warn-text">{p}</p>)}
      <div className="row-btns">
        <label className="check"><input type="checkbox" checked={backup} onChange={(e) => setBackup(e.target.checked)} />Keep a .bak copy of the original file</label>
        <span className="grow" />
        <button className="btn ghost" onClick={onClose}>Cancel</button>
        <button className="btn" disabled={!changed || problems.length > 0 || busy} onClick={save}><Save className="icon" />{busy ? "Saving..." : changed ? "Save " + changed + " change" + (changed > 1 ? "s" : "") : "Save"}</button>
      </div>
      <p className="hint">TekMusic writes to a temporary copy, checks it, and only then replaces the original. The sound itself is never re-encoded.</p>
    </Modal>
  );
}
