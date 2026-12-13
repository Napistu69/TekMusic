//! The ReplayGain scanner: measures tracks (EBU R128), works out album gain per album, and saves
//! the numbers in the library database. Writing tags into your files is a separate, explicit step.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rayon::prelude::*;
use serde::Serialize;
use tekaudio_core::loudness::{album_result, scan_file, Meter};
use tekaudio_core::{GainInfo, Trim};

use crate::db::Library;
use crate::tags::write_replaygain;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RgResult {
    pub path: String,
    pub track_id: Option<i64>,
    pub lufs: Option<f64>,
    pub gain: GainInfo,
    pub error: Option<String>,
}

/// One file to measure; files with the same group key share an album gain.
#[derive(Debug, Clone)]
pub struct RgJob {
    pub path: PathBuf,
    pub track_id: Option<i64>,
    pub group: Option<String>,
}

/// Measures every job (in parallel) and fills in album gain per group.
pub fn measure(jobs: &[RgJob], progress: impl Fn(usize, usize) + Sync) -> Vec<RgResult> {
    let total = jobs.len();
    let done = std::sync::atomic::AtomicUsize::new(0);
    let measured: Vec<(Option<(tekaudio_core::LoudnessResult, Meter)>, Option<String>)> = jobs
        .par_iter()
        .map(|j| {
            let r = scan_file(&j.path, Trim::default());
            progress(done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1, total);
            match r {
                // EBU R128 needs at least one 0.4 s block above the silence gate.
                Ok((l, _)) if !l.integrated_lufs.is_finite() => (None, Some("no measurable loudness (silent, or shorter than 0.4 s); left unchanged".to_string())),
                Ok(x) => (Some(x), None),
                Err(e) => (None, Some(e.to_string())),
            }
        })
        .collect();
    let mut groups: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, j) in jobs.iter().enumerate() {
        if let (Some(g), Some(_)) = (&j.group, &measured[i].0) {
            groups.entry(g.as_str()).or_default().push(i);
        }
    }
    let mut album: Vec<Option<(f64, f64)>> = vec![None; jobs.len()];
    let mut meters: Vec<Option<Meter>> = Vec::new();
    let mut results: Vec<Option<tekaudio_core::LoudnessResult>> = Vec::new();
    let mut errors: Vec<Option<String>> = Vec::new();
    for (m, e) in measured {
        match m {
            Some((r, meter)) => {
                results.push(Some(r));
                meters.push(Some(meter));
            }
            None => {
                results.push(None);
                meters.push(None);
            }
        }
        errors.push(e);
    }
    for idx in groups.values() {
        let ms: Vec<Meter> = idx.iter().filter_map(|&i| meters[i].take()).collect();
        if let Ok(a) = album_result(&ms) {
            for &i in idx {
                album[i] = Some((a.gain_db, a.true_peak));
            }
        }
    }
    jobs.iter()
        .enumerate()
        .map(|(i, j)| {
            let r = results[i];
            RgResult {
                path: j.path.to_string_lossy().into_owned(),
                track_id: j.track_id,
                lufs: r.map(|r| r.integrated_lufs),
                gain: GainInfo {
                    track_gain: r.map(|r| round2(r.gain_db)),
                    track_peak: r.map(|r| round6(r.true_peak)),
                    album_gain: album[i].map(|a| round2(a.0)),
                    album_peak: album[i].map(|a| round6(a.1)),
                },
                error: errors[i].clone(),
            }
        })
        .collect()
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}
fn round6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

/// Jobs for library tracks; tracks of one album share an album gain.
pub fn jobs_for_tracks(lib: &Library, ids: &[i64]) -> crate::db::Result<Vec<RgJob>> {
    Ok(lib
        .tracks_by_ids(ids)?
        .into_iter()
        .filter(|t| !t.missing)
        .map(|t| RgJob { path: t.file(), track_id: Some(t.id), group: t.album_id.map(|a| format!("album:{a}")) })
        .collect())
}

/// Jobs for loose files; files in one folder count as one album.
pub fn jobs_for_files(paths: &[PathBuf], as_album: bool) -> Vec<RgJob> {
    paths
        .iter()
        .map(|p| RgJob { path: p.clone(), track_id: None, group: as_album.then(|| p.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned()) })
        .collect()
}

/// Saves results into the database (source "scan"). Never touches your files.
pub fn save_to_library(lib: &Library, results: &[RgResult]) -> crate::db::Result<usize> {
    let mut n = 0;
    for r in results {
        if let (Some(id), None) = (r.track_id, &r.error) {
            lib.set_replaygain(id, &r.gain, "scan")?;
            n += 1;
        }
    }
    Ok(n)
}

/// The explicit "Write tags to files" step. Returns (written, errors).
pub fn write_to_files(results: &[RgResult], backup: bool) -> (usize, Vec<String>) {
    let mut ok = 0;
    let mut errs = Vec::new();
    for r in results.iter().filter(|r| r.error.is_none()) {
        match write_replaygain(Path::new(&r.path), &r.gain, backup) {
            Ok(_) => ok += 1,
            Err(e) => errs.push(format!("{}: {e}", r.path)),
        }
    }
    (ok, errs)
}
