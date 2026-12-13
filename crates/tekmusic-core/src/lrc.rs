//! Synced lyrics: our own .lrc parser.
//! Supports [mm:ss.xx] and [mm:ss:xx] / [mm:ss] stamps, several stamps on one line, [offset:+/-ms],
//! the [ti:] [ar:] [al:] tags, and "enhanced" word stamps <mm:ss.xx>. Text with no stamps at
//! all is kept as plain (unsynced) lyrics. Sidecar .lrc next to the song wins over embedded lyrics.

use std::path::{Path, PathBuf};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// None for unsynced lyrics.
    pub time_ms: Option<i64>,
    pub text: String,
    pub words: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    pub synced: bool,
    pub lines: Vec<Line>,
    /// From the file's [offset:] tag, already applied to the line times.
    pub file_offset_ms: i64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    /// "sidecar" or "embedded".
    pub source: String,
}

/// "mm:ss.xx", "mm:ss:xx", "mm:ss", "h:mm:ss.xxx" -> milliseconds.
pub fn parse_stamp(s: &str) -> Option<i64> {
    let s = s.trim();
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.len() {
        2 => (0i64, parts[0], parts[1].to_string()),
        3 if parts[2].len() <= 3 && parts[1].len() == 2 && !parts[1].contains('.') && parts[0].len() <= 2 && !parts[2].contains('.') && parts[2].len() == 2 && parts[0].parse::<i64>().ok()? < 100 => {
            // mm:ss:xx (centiseconds after a colon)
            (0, parts[0], format!("{}.{}", parts[1], parts[2]))
        }
        3 => (parts[0].parse::<i64>().ok()?, parts[1], parts[2].to_string()),
        _ => return None,
    };
    let m: i64 = m.parse().ok()?;
    let (whole, frac) = match sec.split_once('.') {
        Some((a, b)) => (a, b),
        None => (sec.as_str(), ""),
    };
    let secs: i64 = whole.parse().ok()?;
    if secs >= 60 || m < 0 {
        return None;
    }
    let frac_ms = match frac.len() {
        0 => 0,
        1 => frac.parse::<i64>().ok()? * 100,
        2 => frac.parse::<i64>().ok()? * 10,
        _ => frac[..3].parse::<i64>().ok()?,
    };
    Some(((h * 60 + m) * 60 + secs) * 1000 + frac_ms)
}

fn parse_words(text: &str) -> (String, Vec<Word>) {
    let mut words = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    let mut cur_time: Option<i64> = None;
    let mut cur_text = String::new();
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else { break };
        let stamp = &rest[start + 1..start + end];
        let Some(t) = parse_stamp(stamp) else {
            cur_text.push_str(&rest[..start + end + 1]);
            plain.push_str(&rest[..start + end + 1]);
            rest = &rest[start + end + 1..];
            continue;
        };
        let before = &rest[..start];
        cur_text.push_str(before);
        plain.push_str(before);
        if let Some(ct) = cur_time {
            if !cur_text.trim().is_empty() {
                words.push(Word { time_ms: ct, text: cur_text.clone() });
            }
        }
        cur_text.clear();
        cur_time = Some(t);
        rest = &rest[start + end + 1..];
    }
    cur_text.push_str(rest);
    plain.push_str(rest);
    if let Some(ct) = cur_time {
        if !cur_text.trim().is_empty() {
            words.push(Word { time_ms: ct, text: cur_text });
        }
    }
    (plain.trim().to_string(), words)
}

pub fn parse(text: &str) -> Lyrics {
    let mut ly = Lyrics::default();
    let mut timed: Vec<Line> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    for raw in text.lines() {
        let mut line = raw.trim_start_matches('\u{feff}').trim();
        let mut stamps = Vec::new();
        let mut is_tag = false;
        while line.starts_with('[') {
            let Some(end) = line.find(']') else { break };
            let inner = &line[1..end];
            if let Some(t) = parse_stamp(inner) {
                stamps.push(t);
            } else if let Some((k, v)) = inner.split_once(':') {
                let v = v.trim().to_string();
                match k.trim().to_ascii_lowercase().as_str() {
                    "offset" => ly.file_offset_ms = v.trim_start_matches('+').parse().unwrap_or(0),
                    "ti" => ly.title = Some(v),
                    "ar" => ly.artist = Some(v),
                    "al" => ly.album = Some(v),
                    _ => {}
                }
                is_tag = true;
            } else {
                break;
            }
            line = line[end + 1..].trim_start();
        }
        if stamps.is_empty() {
            if !is_tag {
                plain.push(line.to_string());
            }
            continue;
        }
        let (text, words) = parse_words(line);
        for t in stamps {
            timed.push(Line { time_ms: Some(t), text: text.clone(), words: words.clone() });
        }
    }
    if timed.is_empty() {
        while plain.last().is_some_and(|l| l.is_empty()) {
            plain.pop();
        }
        while plain.first().is_some_and(|l| l.is_empty()) {
            plain.remove(0);
        }
        ly.lines = plain.into_iter().map(|t| Line { time_ms: None, text: t, words: vec![] }).collect();
        ly.synced = false;
        return ly;
    }
    // LRC rule: a positive offset makes lyrics appear sooner.
    let off = ly.file_offset_ms;
    for l in timed.iter_mut() {
        l.time_ms = l.time_ms.map(|t| (t - off).max(0));
        for w in l.words.iter_mut() {
            w.time_ms = (w.time_ms - off).max(0);
        }
    }
    timed.sort_by_key(|l| l.time_ms);
    ly.lines = timed;
    ly.synced = true;
    ly
}

/// Does this text look like LRC (embedded lyrics tags sometimes carry it)?
pub fn looks_synced(text: &str) -> bool {
    text.lines().filter(|l| l.trim_start().starts_with('[')).filter_map(|l| l.trim_start()[1..].split(']').next()).any(|s| parse_stamp(s).is_some())
}

/// The line to highlight at `pos_ms` (with the user's extra offset; + shows lyrics sooner).
pub fn line_at(ly: &Lyrics, pos_ms: i64, user_offset_ms: i64) -> Option<usize> {
    if !ly.synced {
        return None;
    }
    let t = pos_ms + user_offset_ms;
    let idx = ly.lines.partition_point(|l| l.time_ms.unwrap_or(0) <= t);
    idx.checked_sub(1)
}

pub fn sidecar_path(audio: &Path) -> PathBuf {
    audio.with_extension("lrc")
}

/// Sidecar .lrc first (any case of the extension), then the embedded lyrics text.
pub fn load_for_track(audio: &Path, embedded: Option<&str>) -> Option<Lyrics> {
    let candidates = [audio.with_extension("lrc"), audio.with_extension("LRC")];
    for c in candidates {
        if let Ok(bytes) = std::fs::read(&c) {
            let text = String::from_utf8_lossy(&bytes);
            let mut l = parse(&text);
            l.source = "sidecar".into();
            if !l.lines.is_empty() {
                return Some(l);
            }
        }
    }
    let text = embedded?.trim();
    if text.is_empty() {
        return None;
    }
    let mut l = parse(text);
    l.source = "embedded".into();
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps() {
        assert_eq!(parse_stamp("01:02.50"), Some(62_500));
        assert_eq!(parse_stamp("01:02.5"), Some(62_500));
        assert_eq!(parse_stamp("01:02.505"), Some(62_505));
        assert_eq!(parse_stamp("01:02"), Some(62_000));
        assert_eq!(parse_stamp("01:02:50"), Some(62_500));
        assert_eq!(parse_stamp("1:01:02.00"), Some(3_662_000));
        assert_eq!(parse_stamp("ar"), None);
        assert_eq!(parse_stamp("00:75.00"), None);
    }

    #[test]
    fn full_lrc_with_multi_stamps_offset_and_words() {
        let text = "\u{feff}[ti:Song]\n[ar:Björk]\n[offset:+500]\n[00:12.00][00:45.20]Chorus line\n[00:05.00]<00:05.00>Hel<00:05.40>lo <00:06.00>world\n\n[00:30.00]Verse";
        let l = parse(text);
        assert!(l.synced);
        assert_eq!(l.title.as_deref(), Some("Song"));
        assert_eq!(l.artist.as_deref(), Some("Björk"));
        assert_eq!(l.file_offset_ms, 500);
        let times: Vec<i64> = l.lines.iter().map(|x| x.time_ms.unwrap()).collect();
        assert_eq!(times, vec![4_500, 11_500, 29_500, 44_700], "sorted, +500 ms offset shows lines sooner");
        assert_eq!(l.lines[0].text, "Hello world");
        assert_eq!(l.lines[0].words.len(), 3);
        assert_eq!(l.lines[0].words[1], Word { time_ms: 4_900, text: "lo ".into() });
        assert_eq!(l.lines[1].text, "Chorus line");
        assert_eq!(l.lines[3].text, "Chorus line");
        assert_eq!(line_at(&l, 0, 0), None);
        assert_eq!(line_at(&l, 12_000, 0), Some(1));
        assert_eq!(line_at(&l, 29_000, 600), Some(2), "user offset +600 ms");
        assert_eq!(line_at(&l, 99_000, 0), Some(3));
    }

    #[test]
    fn unsynced_text_and_detection() {
        let l = parse("\nFirst line\nSecond line\n\n");
        assert!(!l.synced);
        assert_eq!(l.lines.len(), 2);
        assert!(line_at(&l, 1000, 0).is_none());
        assert!(looks_synced("[00:01.00]x"));
        assert!(!looks_synced("[Chorus]\nla la"));
    }

    #[test]
    fn sidecar_wins_over_embedded() {
        let d = tempfile::tempdir().unwrap();
        let song = d.path().join("song.flac");
        std::fs::write(&song, b"x").unwrap();
        let l = load_for_track(&song, Some("[00:01.00]embedded")).unwrap();
        assert_eq!(l.source, "embedded");
        std::fs::write(sidecar_path(&song), "[00:02.00]sidecar").unwrap();
        let l = load_for_track(&song, Some("[00:01.00]embedded")).unwrap();
        assert_eq!(l.source, "sidecar");
        assert_eq!(l.lines[0].text, "sidecar");
    }
}
