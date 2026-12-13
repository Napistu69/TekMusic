//! The 10-point self-check behind `tekmusic-cli diagnose` and `TekMusic.exe --diagnose`.
//! It needs no sound card, no internet and no music of your own: it uses tiny built-in clips.

use std::path::Path;
use std::time::Instant;

use serde::Serialize;
use tekaudio_core::decode::{Decoder, Trim};
use tekaudio_core::eq::{EqSettings, Equalizer, EQ_BANDS_HZ};
use tekaudio_core::fixtures;
use tekaudio_core::pipeline::{render_to_vec, Source};

use crate::db::{Library, TrackRecord};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub detail: String,
    pub ms: u128,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub version: String,
    pub checks: Vec<Check>,
    pub passed: usize,
    pub ok: bool,
}

impl Report {
    pub fn to_text(&self) -> String {
        let mut s = format!("TekMusic {} self-check (offline, no sound card needed)\n", self.version);
        for (i, c) in self.checks.iter().enumerate() {
            s.push_str(&format!("{:>2}. {}  {:<28} {}  ({} ms)\n", i + 1, if c.ok { "PASS" } else { "FAIL" }, c.name, c.detail, c.ms));
        }
        s.push_str(&format!("Result: {}/{} PASS{}\n", self.passed, self.checks.len(), if self.ok { "" } else { " - see FAIL lines above" }));
        s
    }
}

/// What the calling program knows about itself.
pub struct Context<'a> {
    /// Crates linked into the calling executable (from its build script), for the offline check.
    pub linked_crates: Option<&'a [String]>,
    /// Name shown in the offline check (e.g. "tekmusic-cli" or "TekMusic.exe").
    pub exe_name: &'a str,
}

fn run(name: &str, f: impl FnOnce() -> Result<String, String>) -> Check {
    let t = Instant::now();
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("crashed (panic)".into()));
    let ms = t.elapsed().as_millis();
    match r {
        Ok(d) => Check { name: name.into(), ok: true, detail: d, ms },
        Err(d) => Check { name: name.into(), ok: false, detail: d, ms },
    }
}

fn ensure(cond: bool, msg: impl Into<String>) -> Result<(), String> {
    if cond { Ok(()) } else { Err(msg.into()) }
}

pub fn run_diagnostics(ctx: &Context) -> Report {
    let tmp = tempfile::tempdir();
    let dir = tmp.as_ref().map(|d| d.path().to_path_buf()).unwrap_or_else(|_| std::env::temp_dir());
    let checks = vec![
        run("SQLite FTS5 library search", check_fts5),
        run("Audio decoders", || check_decoders(&dir)),
        run("Gapless offline render", || check_gapless(&dir)),
        run("10-band EQ sweep", check_eq),
        run("ReplayGain / EBU R128", check_loudness),
        run("Tag round-trip (lofty)", || check_tags(&dir)),
        run("Synced lyrics (.lrc)", check_lrc),
        run("Playlists (.m3u8)", || check_m3u(&dir)),
        run("Audio device probe", check_device),
        run("Offline / zero network", || check_offline(ctx)),
    ];
    let passed = checks.iter().filter(|c| c.ok).count();
    Report { version: crate::VERSION.into(), ok: passed == checks.len(), passed, checks }
}

fn check_fts5() -> Result<String, String> {
    let lib = Library::open_in_memory()?;
    ensure(lib.has_fts5(), "SQLite was built without FTS5")?;
    let root = lib.add_root(&std::env::temp_dir().join("tekmusic-selfcheck-root"))?;
    let words = ["Velvet", "Echo", "Midnight", "Café", "Björk", "Tōkyō", "River", "Glass", "Ember", "Jungle"];
    lib.write_batch(|lib| {
        for i in 0..5000usize {
            let rec = TrackRecord {
                root_id: root,
                rel_path: format!("a{}/t{i}.flac", i % 97),
                title: format!("{} {} {i}", words[i % 10], words[(i / 10) % 10]),
                artist: Some(format!("{} Artist {}", words[(i / 3) % 10], i % 250)),
                album: Some(format!("{} Album {}", words[(i / 7) % 10], i % 500)),
                duration_ms: 200_000,
                codec: "FLAC".into(),
                container: "flac".into(),
                lossless: true,
                disc_no: 1,
                ..Default::default()
            };
            lib.upsert_track(&rec)?;
        }
        Ok(())
    })?;
    let hits = lib.search("cafe bjo", 50)?;
    ensure(!hits.is_empty(), "accent-folded search found nothing")?;
    ensure(hits.iter().all(|t| t.title.contains("Café") || t.artist.contains("Café") || t.album.contains("Café")), "search returned wrong rows")?;
    let mut times = Vec::new();
    for q in ["mid", "velvet ec", "tok", "glass riv", "emb"] {
        let t = Instant::now();
        let n = lib.search(q, 50)?.len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        ensure(n > 0, format!("no results for \"{q}\""))?;
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[times.len() / 2];
    ensure(median < 50.0, format!("search too slow: {median:.1} ms"))?;
    Ok(format!("SQLite {}, FTS5 on, 5,000 tracks, search {median:.1} ms", lib.sqlite_version()))
}

fn check_decoders(dir: &Path) -> Result<String, String> {
    let mut ok = Vec::new();
    for f in fixtures::all() {
        let paths = fixtures::write_parts(&f, dir).map_err(|e| e.to_string())?;
        let mut d = Decoder::open(&paths[0], Trim::default()).map_err(|e| format!("{}: {e}", f.codec))?;
        let pcm = d.read_all().map_err(|e| format!("{}: {e}", f.codec))?;
        let frames = (pcm.len() / 2) as u64;
        ensure(frames == fixtures::PARTS[0], format!("{} decoded {frames} frames, expected {}", f.codec, fixtures::PARTS[0]))?;
        ok.push(f.codec);
    }
    Ok(ok.join(", "))
}

fn check_gapless(dir: &Path) -> Result<String, String> {
    let reference = {
        let p = dir.join("reference.wav");
        std::fs::write(&p, fixtures::REFERENCE_WAV).map_err(|e| e.to_string())?;
        Decoder::open(&p, Trim::default()).and_then(|mut d| d.read_all()).map_err(|e| e.to_string())?
    };
    let total: u64 = fixtures::PARTS.iter().sum();
    let mut done = Vec::new();
    for f in fixtures::all() {
        let paths = fixtures::write_parts(&f, dir).map_err(|e| e.to_string())?;
        let srcs: Vec<Source> = paths.iter().enumerate().map(|(i, p)| Source::new(p, i as u64)).collect();
        let (out, rep) = render_to_vec(&srcs, None, None, EqSettings::default()).map_err(|e| e.to_string())?;
        ensure(rep.frames == total, format!("{}: {} frames, expected {total}", f.codec, rep.frames))?;
        ensure(
            rep.boundaries.iter().map(|b| b.frame).collect::<Vec<_>>() == vec![0, fixtures::PARTS[0], fixtures::PARTS[0] + fixtures::PARTS[1]],
            format!("{}: track boundaries not sample-exact", f.codec),
        )?;
        let err = (out.iter().zip(&reference).map(|(a, b)| ((a - b) as f64).powi(2)).sum::<f64>() / out.len() as f64).sqrt();
        let limit = if f.lossless { 0.0 } else { 0.02 };
        ensure(err <= limit, format!("{}: error {err:.4} > {limit}", f.codec))?;
        done.push(f.codec);
    }
    Ok(format!("3 parts -> 1 stream, exact length, {} formats ({})", done.len(), done.join(", ")))
}

fn sine(rate: u32, hz: f64, amp: f64, secs: f64, ch: usize) -> Vec<f32> {
    let n = (rate as f64 * secs) as usize;
    let mut v = Vec::with_capacity(n * ch);
    for i in 0..n {
        let s = (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin()) as f32;
        for _ in 0..ch {
            v.push(s);
        }
    }
    v
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn check_eq() -> Result<String, String> {
    let rate = 48_000;
    let mut worst = 0f64;
    for (i, hz) in EQ_BANDS_HZ.iter().enumerate() {
        for gain in [-6.0, 6.0] {
            let mut s = EqSettings { enabled: true, auto_preamp: false, ..Default::default() };
            s.bands_db[i] = gain;
            let mut e = Equalizer::new(rate, 1, s);
            let mut x = sine(rate, *hz, 0.1, (40.0 / hz).max(0.25) + 0.25, 1);
            let before = rms(&x[x.len() / 2..]);
            e.process(&mut x);
            let got = 20.0 * (rms(&x[x.len() / 2..]) / before).log10();
            worst = worst.max((got - gain).abs());
        }
    }
    ensure(worst <= 0.5, format!("band error {worst:.2} dB > 0.5 dB"))?;
    Ok(format!("10 bands x +/-6 dB, worst error {worst:.3} dB (limit 0.5)"))
}

fn check_loudness() -> Result<String, String> {
    let amp = 10f64.powf(-23.0 / 20.0);
    let x = sine(48_000, 1000.0, amp, 10.0, 2);
    let mut m = tekaudio_core::loudness::Meter::new(2, 48_000)?;
    m.add(&x)?;
    let r = m.result()?;
    ensure((r.integrated_lufs + 23.0).abs() <= 0.1, format!("measured {:.2} LUFS, expected -23.0", r.integrated_lufs))?;
    ensure((r.gain_db - 5.0).abs() <= 0.1, format!("gain {:.2} dB, expected +5.00", r.gain_db))?;
    Ok(format!("EBU reference tone {:.2} LUFS -> ReplayGain {:+.2} dB", r.integrated_lufs, r.gain_db))
}

fn check_tags(dir: &Path) -> Result<String, String> {
    let mut done = Vec::new();
    for f in fixtures::all().into_iter().filter(|f| matches!(f.codec, "FLAC" | "MP3" | "Vorbis" | "AAC-LC")) {
        let p = dir.join(format!("tagtest-{}.{}", f.codec.replace('-', ""), f.ext));
        std::fs::write(&p, f.parts[0]).map_err(|e| e.to_string())?;
        let before = Decoder::open(&p, Trim::default()).and_then(|mut d| d.read_all()).map_err(|e| e.to_string())?;
        let edit = crate::tags::TagEdit {
            title: Some("Sovereign Sound ✓".into()),
            artist: Some("Björk".into()),
            album: Some("Tōkyō".into()),
            album_artist: Some("TekTribe".into()),
            track_no: Some("7".into()),
            ..Default::default()
        };
        crate::tags::write_tags(&p, &edit, false)?;
        let t = crate::tags::read_tags(&p)?;
        ensure(t.title.as_deref() == Some("Sovereign Sound ✓") && t.artist.as_deref() == Some("Björk") && t.track_no == Some(7), format!("{}: tags did not read back", f.codec))?;
        let after = Decoder::open(&p, Trim::default()).and_then(|mut d| d.read_all()).map_err(|e| e.to_string())?;
        ensure(before == after, format!("{}: audio changed after writing tags", f.codec))?;
        done.push(f.codec);
    }
    Ok(format!("write -> read back -> audio unchanged: {}", done.join(", ")))
}

fn check_lrc() -> Result<String, String> {
    let l = crate::lrc::parse("[ti:Test]\n[offset:+250]\n[00:01.00][00:03.50]Twice\n[00:02.00]<00:02.00>Word <00:02.50>by word\n");
    ensure(l.synced && l.lines.len() == 3, "wrong line count")?;
    let t: Vec<i64> = l.lines.iter().filter_map(|x| x.time_ms).collect();
    ensure(t == vec![750, 1750, 3250], format!("wrong times {t:?}"))?;
    ensure(l.lines[1].words.len() == 2, "enhanced word stamps not read")?;
    ensure(crate::lrc::line_at(&l, 2000, 0) == Some(1), "wrong highlighted line")?;
    Ok("stamps, repeats, [offset:], word timing".into())
}

fn check_m3u(dir: &Path) -> Result<String, String> {
    let a = dir.join("Album").join("01 Song.flac");
    let b = dir.join("Other Folder").join("02 Mötley.mp3");
    let base = dir.join("Playlists");
    let items = [
        crate::m3u::WriteItem { path: &a, duration_ms: Some(61_000), artist: Some("A"), title: Some("Song") },
        crate::m3u::WriteItem { path: &b, duration_ms: Some(1_500), artist: None, title: Some("Mötley") },
    ];
    let text = crate::m3u::write(&items, &base, true);
    ensure(text.starts_with("#EXTM3U"), "missing header")?;
    let back = crate::m3u::parse(&text, &base);
    ensure(back.len() == 2 && back[0].path == a && back[1].path == b, "paths did not survive the round trip")?;
    ensure(!text.contains(&dir.display().to_string()), "paths were not written relative")?;
    Ok("UTF-8, #EXTINF, relative paths, round trip exact".into())
}

fn check_device() -> Result<String, String> {
    let p = tekaudio_core::output::probe_devices();
    Ok(format!("{} ({} output device{}). {}", p.backend, p.devices.len(), if p.devices.len() == 1 { "" } else { "s" }, p.note))
}

fn check_offline(ctx: &Context) -> Result<String, String> {
    let linked = ctx.linked_crates.ok_or("this build does not know which crates it links")?;
    let bad = crate::linked_names::forbidden_in(linked);
    ensure(bad.is_empty(), format!("{} links network/telemetry crates: {}", ctx.exe_name, bad.join(", ")))?;
    let s = crate::settings::Settings::default();
    ensure(!s.update_check && s.network_hosts.is_empty(), "defaults would contact the network")?;
    Ok(format!("{} links {} crates, none can open a network connection; update check off; network hosts: none", ctx.exe_name, linked.len()))
}
