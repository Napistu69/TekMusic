//! Tags with `lofty` (MIT/Apache): read titles, artists, album, track numbers, ReplayGain,
//! Opus R128 gains, lyrics and pictures; write them back only when you press Save.
//!
//! Writing is atomic: the file is copied to a temporary file in the same folder, the tags are
//! written there and read back to check, an optional backup (.bak) is made, and only then does the
//! temporary file replace the original. If anything fails the original is untouched.

use std::path::{Path, PathBuf};

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::prelude::{Accessor, ItemKey};
use lofty::probe::Probe;
use lofty::tag::{Tag, TagExt};
use serde::{Deserialize, Serialize};
use tekaudio_core::loudness::{format_gain, format_peak, parse_gain_db, parse_peak, r128_to_replaygain_db, OPUS_R128_OFFSET_DB};
use tekaudio_core::GainInfo;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagData {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub track_no: Option<i64>,
    pub disc_no: Option<i64>,
    pub comment: Option<String>,
    pub compilation: bool,
    pub gain: GainInfo,
    /// "replaygain" or "r128" when the file carried loudness tags.
    pub gain_tag: Option<String>,
    pub lyrics: Option<String>,
    pub has_picture: bool,
    pub duration_ms: i64,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub channels: Option<i64>,
    pub bitrate_kbps: Option<i64>,
    pub codec: String,
    pub container: String,
    pub lossless: bool,
    pub gapless_delay: Option<i64>,
    pub gapless_padding: Option<i64>,
}

fn file_kind(ft: FileType) -> (&'static str, &'static str, bool) {
    match ft {
        FileType::Flac => ("FLAC", "flac", true),
        FileType::Mpeg => ("MP3", "mp3", false),
        FileType::Opus => ("Opus", "ogg", false),
        FileType::Vorbis => ("Vorbis", "ogg", false),
        FileType::Speex => ("Speex", "ogg", false),
        FileType::Wav => ("PCM", "wav", true),
        FileType::Aiff => ("PCM", "aiff", true),
        FileType::Mp4 => ("AAC", "mp4", false),
        FileType::Aac => ("AAC", "adts", false),
        FileType::Ape => ("APE", "ape", true),
        FileType::WavPack => ("WavPack", "wv", true),
        _ => ("Unknown", "unknown", false),
    }
}

fn s(v: Option<std::borrow::Cow<'_, str>>) -> Option<String> {
    v.map(|x| x.trim().to_string()).filter(|x| !x.is_empty())
}

fn first_text(tags: &[&Tag], key: ItemKey) -> Option<String> {
    tags.iter().find_map(|t| t.get_string(key).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()))
}

/// Reads tags and audio properties (no pictures: fast enough for a 50,000-file scan).
pub fn read_tags(path: &Path) -> Result<TagData> {
    let tf = Probe::open(path)
        .map_err(|e| e.to_string())?
        .options(ParseOptions::new().read_cover_art(false))
        .read()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(tag_data(path, &tf))
}

fn tag_data(path: &Path, tf: &TaggedFile) -> TagData {
    let mut d = TagData::default();
    let (codec, container, lossless) = file_kind(tf.file_type());
    d.codec = codec.into();
    d.container = container.into();
    d.lossless = lossless;
    let p = tf.properties();
    d.duration_ms = p.duration().as_millis() as i64;
    d.sample_rate = p.sample_rate().map(|v| v as i64);
    d.bit_depth = p.bit_depth().map(|v| v as i64);
    d.channels = p.channels().map(|v| v as i64);
    d.bitrate_kbps = p.audio_bitrate().or(p.overall_bitrate()).map(|v| v as i64);
    if tf.file_type() == FileType::Mp4 {
        // AAC or ALAC? Ask the decoder (cheap: headers only).
        if let Ok(info) = tekaudio_core::decode::probe(path) {
            if info.codec.eq_ignore_ascii_case("alac") {
                d.codec = "ALAC".into();
                d.lossless = true;
            }
        }
        if let Some(g) = tekaudio_core::mp4gapless::read_mp4_gapless(path, None) {
            d.gapless_delay = Some(g.delay as i64);
            d.gapless_padding = Some(g.padding as i64);
        }
    }
    let mut tags: Vec<&Tag> = Vec::new();
    if let Some(t) = tf.primary_tag() {
        tags.push(t);
    }
    for t in tf.tags() {
        if !tags.iter().any(|x| std::ptr::eq(*x, t)) {
            tags.push(t);
        }
    }
    for t in &tags {
        d.title = d.title.or_else(|| s(t.title()));
        d.artist = d.artist.or_else(|| s(t.artist()));
        d.album = d.album.or_else(|| s(t.album()));
        d.genre = d.genre.or_else(|| s(t.genre()));
        d.comment = d.comment.or_else(|| s(t.comment()));
        d.track_no = d.track_no.or(t.track().map(|v| v as i64));
        d.disc_no = d.disc_no.or(t.disk().map(|v| v as i64));
        d.year = d.year.or(t.date().map(|ts| ts.year as i64));
        d.has_picture |= t.picture_count() > 0;
    }
    if d.year.is_none() {
        d.year = first_text(&tags, ItemKey::Year).and_then(|y| y.get(..4).and_then(|x| x.parse().ok()));
    }
    d.album_artist = first_text(&tags, ItemKey::AlbumArtist);
    d.compilation = first_text(&tags, ItemKey::FlagCompilation).is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
    d.lyrics = first_text(&tags, ItemKey::Lyrics).or_else(|| first_text(&tags, ItemKey::UnsyncLyrics));
    let tg = first_text(&tags, ItemKey::ReplayGainTrackGain).and_then(|v| parse_gain_db(&v));
    let ag = first_text(&tags, ItemKey::ReplayGainAlbumGain).and_then(|v| parse_gain_db(&v));
    if tg.is_some() || ag.is_some() {
        d.gain = GainInfo {
            track_gain: tg,
            track_peak: first_text(&tags, ItemKey::ReplayGainTrackPeak).and_then(|v| parse_peak(&v)),
            album_gain: ag,
            album_peak: first_text(&tags, ItemKey::ReplayGainAlbumPeak).and_then(|v| parse_peak(&v)),
        };
        d.gain_tag = Some("replaygain".into());
    } else {
        let r = |k| first_text(&tags, k).and_then(|v| v.trim().parse::<i32>().ok()).map(r128_to_replaygain_db);
        let (rt, ra) = (r(ItemKey::R128TrackGain), r(ItemKey::R128AlbumGain));
        if rt.is_some() || ra.is_some() {
            d.gain = GainInfo { track_gain: rt, track_peak: None, album_gain: ra, album_peak: None };
            d.gain_tag = Some("r128".into());
        }
    }
    d
}

/// The front cover (or any picture) embedded in the file: (bytes, mime type).
pub fn read_picture(path: &Path) -> Option<(Vec<u8>, String)> {
    let tf = Probe::open(path).ok()?.options(ParseOptions::new().read_cover_art(true)).read().ok()?;
    let mut best: Option<(Vec<u8>, String)> = None;
    for t in tf.tags() {
        for p in t.pictures() {
            let mime = p.mime_type().map(|m| m.as_str().to_string()).unwrap_or_else(|| "image/jpeg".into());
            if p.pic_type() == PictureType::CoverFront {
                return Some((p.data().to_vec(), mime));
            }
            if best.is_none() {
                best = Some((p.data().to_vec(), mime));
            }
        }
    }
    best
}

/// A tag edit. `None` = leave as is; `Some("")` = remove the field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagEdit {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<String>,
    pub track_no: Option<String>,
    pub disc_no: Option<String>,
    pub comment: Option<String>,
    pub lyrics: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WriteReport {
    pub path: String,
    pub backup: Option<String>,
}

fn apply_text(tag: &mut Tag, key: ItemKey, v: &Option<String>) {
    if let Some(v) = v {
        tag.remove_key(key);
        if !v.trim().is_empty() {
            tag.insert_text(key, v.trim().to_string());
        }
    }
}

fn apply_edit(tag: &mut Tag, e: &TagEdit) -> Result<()> {
    if let Some(v) = &e.title {
        if v.trim().is_empty() { tag.remove_title() } else { tag.set_title(v.trim().to_string()) }
    }
    if let Some(v) = &e.artist {
        if v.trim().is_empty() { tag.remove_artist() } else { tag.set_artist(v.trim().to_string()) }
    }
    if let Some(v) = &e.album {
        if v.trim().is_empty() { tag.remove_album() } else { tag.set_album(v.trim().to_string()) }
    }
    if let Some(v) = &e.genre {
        if v.trim().is_empty() { tag.remove_genre() } else { tag.set_genre(v.trim().to_string()) }
    }
    if let Some(v) = &e.comment {
        if v.trim().is_empty() { tag.remove_comment() } else { tag.set_comment(v.trim().to_string()) }
    }
    apply_text(tag, ItemKey::AlbumArtist, &e.album_artist);
    if let Some(v) = &e.track_no {
        if v.trim().is_empty() {
            tag.remove_track();
        } else {
            tag.set_track(v.trim().parse::<u32>().map_err(|_| format!("track number \"{v}\" is not a whole number"))?);
        }
    }
    if let Some(v) = &e.disc_no {
        if v.trim().is_empty() {
            tag.remove_disk();
        } else {
            tag.set_disk(v.trim().parse::<u32>().map_err(|_| format!("disc number \"{v}\" is not a whole number"))?);
        }
    }
    if let Some(v) = &e.year {
        tag.remove_key(ItemKey::RecordingDate);
        tag.remove_key(ItemKey::Year);
        let y = v.trim();
        if !y.is_empty() {
            let n: u16 = y.parse().map_err(|_| format!("year \"{y}\" is not a year"))?;
            tag.insert_text(ItemKey::RecordingDate, n.to_string());
        }
    }
    if let Some(v) = &e.lyrics {
        tag.remove_key(ItemKey::Lyrics);
        tag.remove_key(ItemKey::UnsyncLyrics);
        if !v.trim().is_empty() {
            if !tag.insert_text(ItemKey::Lyrics, v.clone()) {
                tag.insert_text(ItemKey::UnsyncLyrics, v.clone());
            }
        }
    }
    Ok(())
}

fn unique_sibling(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut cand = dir.join(format!("{name}{suffix}"));
    let mut n = 1;
    while cand.exists() {
        cand = dir.join(format!("{name}.{n}{suffix}"));
        n += 1;
    }
    cand
}

/// Changes a file's tags safely (temp copy -> write -> verify -> optional backup -> replace).
pub fn modify_atomically(path: &Path, backup: bool, f: impl FnOnce(&mut Tag) -> Result<()>, verify: impl FnOnce(&TagData) -> Result<()>) -> Result<WriteReport> {
    let dir = path.parent().ok_or("file has no folder")?;
    let name = path.file_name().ok_or("no file name")?.to_string_lossy().to_string();
    // Keep the real extension last: lofty picks the format from it.
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tekmusic-{}.tmp.{ext}", std::process::id()));
    std::fs::copy(path, &tmp).map_err(|e| format!("could not copy {} for safe writing: {e}", path.display()))?;
    let result = (|| -> Result<()> {
        let mut tf = Probe::open(&tmp).map_err(|e| e.to_string())?.guess_file_type().map_err(|e| e.to_string())?.read().map_err(|e| e.to_string())?;
        if tf.primary_tag().is_none() {
            let tt = tf.primary_tag_type();
            tf.insert_tag(Tag::new(tt));
        }
        let tag = tf.primary_tag_mut().ok_or("this file type cannot hold tags")?;
        f(tag)?;
        tag.save_to_path(&tmp, WriteOptions::default()).map_err(|e| format!("could not write tags: {e}"))?;
        let back = read_tags(&tmp)?;
        verify(&back)
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    let backup_path = if backup {
        let b = unique_sibling(path, ".bak");
        std::fs::copy(path, &b).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("could not make the backup {}: {e}", b.display())
        })?;
        Some(b)
    } else {
        None
    };
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("could not replace {}: {e}", path.display())
    })?;
    Ok(WriteReport { path: path.display().to_string(), backup: backup_path.map(|p| p.display().to_string()) })
}

/// Saves a tag edit (explicit user action only).
pub fn write_tags(path: &Path, edit: &TagEdit, backup: bool) -> Result<WriteReport> {
    let e2 = edit.clone();
    modify_atomically(
        path,
        backup,
        |tag| apply_edit(tag, edit),
        move |d| {
            let check = |want: &Option<String>, got: &Option<String>, what: &str| -> Result<()> {
                if let Some(w) = want {
                    let w = w.trim();
                    let g = got.as_deref().unwrap_or("");
                    if w != g {
                        return Err(format!("{what} did not stick (wrote \"{w}\", read back \"{g}\")"));
                    }
                }
                Ok(())
            };
            check(&e2.title, &d.title, "title")?;
            check(&e2.artist, &d.artist, "artist")?;
            check(&e2.album, &d.album, "album")?;
            check(&e2.album_artist, &d.album_artist, "album artist")
        },
    )
}

/// Writes ReplayGain values into the file (the separate "Write tags to files" button).
/// Opus files get R128_TRACK_GAIN / R128_ALBUM_GAIN (Q7.8 against -23 LUFS), as RFC 7845 asks.
pub fn write_replaygain(path: &Path, g: &GainInfo, backup: bool) -> Result<WriteReport> {
    let is_opus = Probe::open(path).ok().and_then(|p| p.guess_file_type().ok()).and_then(|p| p.file_type()) == Some(FileType::Opus);
    let g2 = *g;
    modify_atomically(
        path,
        backup,
        |tag| {
            if is_opus {
                for (k, v) in [(ItemKey::R128TrackGain, g.track_gain), (ItemKey::R128AlbumGain, g.album_gain)] {
                    tag.remove_key(k);
                    if let Some(db) = v {
                        tag.insert_text(k, (((db - OPUS_R128_OFFSET_DB) * 256.0).round() as i32).to_string());
                    }
                }
            } else {
                let pairs = [
                    (ItemKey::ReplayGainTrackGain, g.track_gain.map(format_gain)),
                    (ItemKey::ReplayGainTrackPeak, g.track_peak.map(format_peak)),
                    (ItemKey::ReplayGainAlbumGain, g.album_gain.map(format_gain)),
                    (ItemKey::ReplayGainAlbumPeak, g.album_peak.map(format_peak)),
                ];
                for (k, v) in pairs {
                    tag.remove_key(k);
                    if let Some(v) = v {
                        if !tag.insert_text(k, v) {
                            return Err("this tag format cannot store ReplayGain".into());
                        }
                    }
                }
            }
            Ok(())
        },
        move |d| match (g2.track_gain, d.gain.track_gain) {
            (Some(w), Some(r)) if (w - r).abs() < 0.01 => Ok(()),
            (None, _) => Ok(()),
            (w, r) => Err(format!("ReplayGain did not stick (wrote {w:?}, read back {r:?})")),
        },
    )
}
