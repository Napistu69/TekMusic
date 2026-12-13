//! .m3u8 playlists: UTF-8, #EXTM3U header, #EXTINF:seconds,Artist - Title, relative paths by
//! default (absolute optional). Our own parser and writer.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Resolved against the playlist's folder.
    pub path: PathBuf,
    /// Exactly as written in the file.
    pub raw: String,
    pub duration_s: Option<i64>,
    pub title: Option<String>,
}

pub fn parse(text: &str, base_dir: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut pending: Option<(Option<i64>, Option<String>)> = None;
    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}').trim();
        if line.is_empty() {
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let (dur, title) = match info.split_once(',') {
                Some((d, t)) => (d.trim().split_whitespace().next().and_then(|x| x.parse::<f64>().ok()).map(|x| x.round() as i64), Some(t.trim().to_string())),
                None => (info.trim().parse::<f64>().ok().map(|x| x.round() as i64), None),
            };
            pending = Some((dur.filter(|d| *d >= 0), title.filter(|t| !t.is_empty())));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let raw = line.to_string();
        let path = resolve(&raw, base_dir);
        let (duration_s, title) = pending.take().unwrap_or((None, None));
        out.push(Entry { path, raw, duration_s, title });
    }
    out
}

fn resolve(raw: &str, base: &Path) -> PathBuf {
    let s = raw.strip_prefix("file:///").map(|r| if cfg!(windows) { r.to_string() } else { format!("/{r}") }).unwrap_or_else(|| raw.to_string());
    let s = s.replace("%20", " ");
    let native: String = if cfg!(windows) { s.replace('/', "\\") } else { s.replace('\\', "/") };
    let p = PathBuf::from(&native);
    let joined = if p.is_absolute() || is_windows_absolute(&s) { p } else { base.join(p) };
    normalize(&joined)
}

fn is_windows_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || s.starts_with("\\\\")
}

/// Removes "." and ".." without touching the disk.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// `target` relative to `base` (both absolute); None when they are on different drives.
pub fn relative_to(target: &Path, base: &Path) -> Option<PathBuf> {
    let (nt, nb) = (normalize(target), normalize(base));
    let t: Vec<Component> = nt.components().collect();
    let b: Vec<Component> = nb.components().collect();
    if t.first() != b.first() {
        return None;
    }
    let common = t.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut out = PathBuf::new();
    for _ in common..b.len() {
        out.push("..");
    }
    for c in &t[common..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

pub struct WriteItem<'a> {
    pub path: &'a Path,
    pub duration_ms: Option<i64>,
    pub artist: Option<&'a str>,
    pub title: Option<&'a str>,
}

/// Writes a playlist for a file that will live in `base_dir`.
pub fn write(items: &[WriteItem], base_dir: &Path, relative: bool) -> String {
    let mut s = String::from("#EXTM3U\n");
    for it in items {
        let dur = it.duration_ms.map(|d| (d as f64 / 1000.0).round() as i64).unwrap_or(-1);
        let label = match (it.artist, it.title) {
            (Some(a), Some(t)) if !a.is_empty() => format!("{a} - {t}"),
            (_, Some(t)) => t.to_string(),
            _ => it.path.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
        };
        s.push_str(&format!("#EXTINF:{dur},{label}\n"));
        let p = if relative { relative_to(it.path, base_dir).unwrap_or_else(|| it.path.to_path_buf()) } else { it.path.to_path_buf() };
        s.push_str(&p.to_string_lossy());
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_relative_and_absolute() {
        let base = Path::new("/music/playlists");
        let a = PathBuf::from("/music/Björk/Homogenic/01 Hunter.flac");
        let b = PathBuf::from("/music/playlists/local.mp3");
        let items = [
            WriteItem { path: &a, duration_ms: Some(255_400), artist: Some("Björk"), title: Some("Hunter") },
            WriteItem { path: &b, duration_ms: None, artist: None, title: None },
        ];
        let text = write(&items, base, true);
        assert!(text.starts_with("#EXTM3U\n#EXTINF:255,Björk - Hunter\n"));
        assert!(text.contains(&format!("..{}Björk", std::path::MAIN_SEPARATOR)));
        assert!(text.contains("#EXTINF:-1,local\nlocal.mp3"));
        let back = parse(&text, base);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].path, a);
        assert_eq!(back[0].duration_s, Some(255));
        assert_eq!(back[0].title.as_deref(), Some("Björk - Hunter"));
        assert_eq!(back[1].path, b);
        assert_eq!(back[1].duration_s, None);
        let abs = write(&items, base, false);
        assert_eq!(parse(&abs, Path::new("/elsewhere"))[0].path, a);
    }

    #[test]
    fn tolerant_parsing() {
        let text = "\u{feff}#EXTM3U\r\n#PLAYLIST:x\r\n#EXTINF:12.6 tvg-id=\"a\",Name\r\nsub\\song.mp3\r\n\r\nfile:///music/x.flac\n";
        let e = parse(text, Path::new("/pl"));
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].duration_s, Some(13));
        assert_eq!(e[0].path, PathBuf::from("/pl/sub/song.mp3"));
        assert_eq!(e[1].path, PathBuf::from("/music/x.flac"));
        assert_eq!(relative_to(Path::new("/a/b/c.mp3"), Path::new("/a/d")).unwrap(), PathBuf::from("../b/c.mp3"));
    }
}
