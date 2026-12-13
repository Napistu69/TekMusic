//! The library scanner. A second scan of an unchanged library is only a quick stat pass:
//! files whose size and modified time did not change are skipped without reading tags.
//! Moved/renamed files are recognised by a quick hash (BLAKE3 of the first 64 KiB + size), so
//! play counts, ratings and playlist entries follow them. Vanished files are marked missing.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Instant;

use rayon::prelude::*;
use serde::Serialize;

use crate::db::{Library, TrackRecord};
use crate::tags::read_tags;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ScanReport {
    pub root: String,
    pub files_seen: usize,
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub moved: usize,
    pub missing: usize,
    pub errors: Vec<String>,
    pub elapsed_ms: u128,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanProgress {
    pub root: String,
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
}

pub fn quick_hash(path: &Path, size: u64) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(_) => return None,
        }
    }
    let mut h = blake3::Hasher::new();
    h.update(&buf[..n]);
    h.update(&size.to_le_bytes());
    Some(h.finalize().as_bytes()[..16].to_vec())
}

fn mtime_ns(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

fn rel_of(root: &Path, p: &Path) -> Option<String> {
    let r = p.strip_prefix(root).ok()?;
    let parts: Vec<String> = r.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
    Some(parts.join("/"))
}

/// Lossy MP4 (AAC) files carry encoder priming that the tag reader counts as playing time;
/// the engine's own MP4 reader knows the real, gapless length.
fn gapless_duration_ms(path: &Path, codec: &str) -> Option<i64> {
    if codec != "AAC" {
        return None;
    }
    let info = tekaudio_core::probe(path).ok()?;
    info.duration_ms().filter(|&d| d > 0).map(|d| d as i64)
}

/// Builds the database record for one file.
pub fn record_for(root_id: i64, root: &Path, path: &Path) -> Result<TrackRecord, String> {
    let md = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let rel = rel_of(root, path).ok_or("file is outside the library folder")?;
    let tags = read_tags(path)?;
    let title = tags.title.clone().unwrap_or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let has_lrc = path.with_extension("lrc").exists() || path.with_extension("LRC").exists();
    Ok(TrackRecord {
        root_id,
        rel_path: rel,
        size: md.len() as i64,
        mtime_ns: mtime_ns(&md),
        quick_hash: quick_hash(path, md.len()),
        title,
        artist: tags.artist,
        album: tags.album,
        album_artist: tags.album_artist,
        genre: tags.genre,
        year: tags.year,
        disc_no: tags.disc_no.unwrap_or(1).max(1),
        track_no: tags.track_no.unwrap_or(0),
        duration_ms: gapless_duration_ms(path, &tags.codec).unwrap_or(tags.duration_ms),
        codec: tags.codec,
        container: tags.container,
        sample_rate: tags.sample_rate,
        bit_depth: tags.bit_depth,
        channels: tags.channels,
        bitrate_kbps: tags.bitrate_kbps,
        lossless: tags.lossless,
        rg_track_gain: tags.gain.track_gain,
        rg_track_peak: tags.gain.track_peak,
        rg_album_gain: tags.gain.album_gain,
        rg_album_peak: tags.gain.album_peak,
        rg_source: tags.gain_tag.map(|_| "tag".to_string()),
        gapless_delay: tags.gapless_delay,
        gapless_padding: tags.gapless_padding,
        has_lrc,
        has_embedded_lyrics: tags.lyrics.is_some(),
        is_compilation: tags.compilation,
    })
}

/// Scans one library folder. `progress` is called now and then (from this thread).
pub fn scan_root(lib: &Library, root_id: i64, root: &Path, mut progress: impl FnMut(ScanProgress)) -> Result<ScanReport, String> {
    let t0 = Instant::now();
    let root_s = root.display().to_string();
    let mut rep = ScanReport { root: root_s.clone(), ..Default::default() };
    if !root.is_dir() {
        return Err(format!("{} is not a folder (is the drive plugged in?)", root.display()));
    }
    let known = lib.known_files(root_id)?;
    let mut seen: HashMap<String, ()> = HashMap::new();
    let mut todo: Vec<PathBuf> = Vec::new();
    progress(ScanProgress { root: root_s.clone(), phase: "listing", done: 0, total: 0 });
    for entry in walkdir::WalkDir::new(root).follow_links(true).into_iter().filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.')) {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() || !crate::is_audio_file(entry.path()) {
            continue;
        }
        rep.files_seen += 1;
        let Some(rel) = rel_of(root, entry.path()) else { continue };
        let unchanged = match (known.get(&rel), entry.metadata()) {
            (Some((_, size, mt, missing)), Ok(md)) => !missing && *size == md.len() as i64 && *mt == mtime_ns(&md),
            _ => false,
        };
        seen.insert(rel, ());
        if unchanged {
            rep.unchanged += 1;
        } else {
            todo.push(entry.into_path());
        }
    }
    let total = todo.len();
    progress(ScanProgress { root: root_s.clone(), phase: "reading tags", done: 0, total });
    let records: Vec<Result<TrackRecord, String>> = todo.par_iter().map(|p| record_for(root_id, root, p).map_err(|e| format!("{}: {e}", p.display()))).collect();
    progress(ScanProgress { root: root_s.clone(), phase: "saving", done: total, total });
    let vanished: Vec<i64> = known.iter().filter(|(rel, (_, _, _, missing))| !*missing && !seen.contains_key(*rel)).map(|(_, (id, ..))| *id).collect();
    lib.write_batch(|lib| {
        // Mark vanished first so moved files can find their old entry.
        lib.mark_missing(&vanished)?;
        for r in records {
            match r {
                Ok(rec) => {
                    let is_new = !known.contains_key(&rec.rel_path);
                    if is_new {
                        if let Some(h) = &rec.quick_hash {
                            if let Some(old) = lib.find_moved(h, rec.size)? {
                                lib.relocate(old, root_id, &rec.rel_path)?;
                                lib.upsert_track(&rec)?;
                                rep.moved += 1;
                                continue;
                            }
                        }
                    }
                    let (_, added) = lib.upsert_track(&rec)?;
                    if added {
                        rep.added += 1;
                    } else {
                        rep.updated += 1;
                    }
                }
                Err(e) => rep.errors.push(e),
            }
        }
        Ok(())
    })?;
    // Count what is still missing after move detection.
    rep.missing = lib.known_files(root_id)?.values().filter(|(_, _, _, m)| *m).count();
    lib.refresh_aggregates()?;
    lib.mark_root_scanned(root_id)?;
    rep.elapsed_ms = t0.elapsed().as_millis();
    progress(ScanProgress { root: root_s, phase: "done", done: total, total });
    Ok(rep)
}

/// Scans every enabled library folder.
pub fn scan_all(lib: &Library, mut progress: impl FnMut(ScanProgress)) -> Vec<Result<ScanReport, String>> {
    let roots = lib.roots().unwrap_or_default();
    roots.iter().filter(|r| r.enabled).map(|r| scan_root(lib, r.id, Path::new(&r.path), &mut progress)).collect()
}
