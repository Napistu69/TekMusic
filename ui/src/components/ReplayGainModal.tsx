import { useEffect, useState } from "react";
import { Gauge, FileAudio } from "lucide-react";
import { Modal } from "./Modal";
import { api } from "../lib/api";
import type { RgSummary } from "../lib/types";
import { formatGain } from "../lib/logic";

/** Measures loudness (EBU R128) and keeps the result in TekMusic's library only.
 *  Writing ReplayGain tags into the files is a separate button. */
export function ReplayGainModal({ ids, onClose, toast }: { ids: number[] | null; onClose(): void; toast(t: string, tone?: "info" | "error"): void }) {
  const [sum, setSum] = useState<RgSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [prog, setProg] = useState({ done: 0, total: 0 });
  const [backup, setBackup] = useState(true);
  const [written, setWritten] = useState<string | null>(null);
  useEffect(() => {
    if (!busy) return;
    const t = setInterval(() => api.rgProgress().then((p) => setProg({ done: p.done, total: p.total })).catch(() => {}), 300);
    return () => clearInterval(t);
  }, [busy]);
  const scan = () => { setBusy(true); setSum(null); setWritten(null); api.rgScan(ids).then(setSum).catch((e) => toast(String(e), "error")).finally(() => setBusy(false)); };
  const write = () => {
    if (!sum || !confirm("Write ReplayGain tags into " + sum.measured + " file(s)? Only the loudness tags change; the sound is not touched.")) return;
    api.rgWriteTags(backup).then(([n, errs]) => { setWritten("Wrote tags into " + n + " file(s)." + (errs.length ? " " + errs.length + " failed: " + errs.slice(0, 3).join("; ") : "")); }).catch((e) => toast(String(e), "error"));
  };
  return (
    <Modal title="ReplayGain loudness scan" onClose={onClose} wide>
      <p>Measures how loud each song really is (EBU R128) so TekMusic can play everything at an even volume. {ids ? ids.length + " track(s) selected." : "Whole library."}</p>
      <p className="hint">Results are saved in TekMusic's library only. Your files stay exactly as they are unless you press "Write tags to files".</p>
      <div className="row-btns">
        <button className="btn" disabled={busy} onClick={scan}><Gauge className="icon" />{busy ? "Measuring " + prog.done + " / " + (prog.total || "?") : "Measure loudness"}</button>
      </div>
      {busy && prog.total ? <div className="progress"><div style={{ width: (100 * prog.done) / prog.total + "%" }} /></div> : null}
      {sum ? (
        <>
          <p><b>{sum.measured}</b> measured{sum.failed ? ", " + sum.failed + " could not be measured" : ""}. Saved to the library.</p>
          <div className="rg-table">
            <div className="rg-row head"><span>File</span><span>LUFS</span><span>Track gain</span><span>Album gain</span></div>
            {sum.results.slice(0, 500).map((r, i) => (
              <div key={i} className={"rg-row" + (r.error ? " bad" : "")}><span className="ellipsis" title={r.path}>{r.path.split(/[\\/]/).pop()}</span>
                {r.error ? <span className="warn-text small rg-err">{r.error}</span> : <><span>{r.lufs?.toFixed(1)}</span><span>{formatGain(r.gain.trackGain)}</span><span>{formatGain(r.gain.albumGain)}</span></>}</div>
            ))}
          </div>
          <div className="row-btns">
            <label className="check"><input type="checkbox" checked={backup} onChange={(e) => setBackup(e.target.checked)} />Keep .bak copies</label>
            <span className="grow" />
            <button className="btn ghost" disabled={!sum.measured} onClick={write}><FileAudio className="icon" />Write tags to files</button>
          </div>
          {written ? <p className="ok-text">{written}</p> : null}
        </>
      ) : null}
    </Modal>
  );
}
