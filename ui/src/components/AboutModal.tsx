import { useState } from "react";
import { GitBranch, Globe, RefreshCw, ShieldCheck } from "lucide-react";
import { Modal } from "./Modal";
import { api, LINKS, VERSION } from "../lib/api";
import type { AppInfo } from "../lib/types";

/** About: what TekMusic is, the MIT licence in plain words, and the two links. */
export function AboutModal({ info, updateCheck, onClose, toast }: { info: AppInfo | null; updateCheck: boolean; onClose(): void; toast(t: string, tone?: "info" | "error"): void }) {
  const open = (u: string) => api.openUrl(u).catch((e) => toast(String(e), "error"));
  const [diag, setDiag] = useState<string | null>(null);
  const runDiag = () => { setDiag("Running the 10-point self-check..."); api.diagnose().then((d) => setDiag(d.text)).catch((e) => setDiag(String(e))); };
  return (
    <Modal title="About" onClose={onClose}>
      <div className="about">
        <img src="/icon.png" alt="" className="about-icon" />
        <div className="brand brand-lg"><span className="tek">Tek</span><span className="music">Music</span></div>
        <span className="muted">Version {VERSION}</span>
        <p>Plays and organises your music files: gapless playback, a 10-band equalizer, ReplayGain levelling, synced lyrics, playlists, a tag editor and fast search, even across tens of thousands of songs.</p>
        <p>No account, no cloud, no telemetry, and no network connections at all.</p>
        <p className="small muted">MIT licence: free to use, copy, change and share, including for money, as long as the licence notice stays with it. It comes with no warranty. © 2026 Napištu / TekTribe Ecosystem.</p>
        <div className="row-btns center">
          <button className="btn" onClick={() => open(LINKS.github)}><GitBranch className="icon" />GitHub</button>
          <button className="btn ghost" onClick={() => open(LINKS.overseer)}><Globe className="icon" />overseer.ae</button>
          <button className="btn ghost" onClick={runDiag}><ShieldCheck className="icon" />Self-check</button>
          {updateCheck ? <button className="btn ghost" onClick={() => open(LINKS.github)}><RefreshCw className="icon" />Check for updates</button> : null}
        </div>
        <p className="hint">{LINKS.github} · {LINKS.overseer}</p>
        {info ? <p className="hint">Library: {info.dataDir}{info.portable ? " (portable)" : ""} · SQLite {info.sqlite} · Sound: {info.audioBackend} · Media keys: {info.mediaKeys}</p> : null}
        {diag ? <pre className="diag">{diag}</pre> : null}
      </div>
    </Modal>
  );
}
