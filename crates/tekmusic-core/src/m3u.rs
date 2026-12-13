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
    let s = raw
        .strip_prefix("file:///")
        .map(|r| if is_windows_absolute(r) { r.to_string() } else { format!("/{r}") })
        .unwrap_or_else(|| raw.to_string());
    let s = s.replace("%20", " ");
    let native: String = if cfg!(windows) { s.replace('/', "\\") } else { s.replace('\\', "/") };
    let p = PathBuf::from(&native);
    let joined = if p.is_absolute() || p.has_root() || is_windows_absolute(&s) { p } else { base.join(p) };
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

/// A path split into its root and its folder/file names, the same way on every operating system.
struct Split {
    /// "" (relative), "/" (Unix), "c:" (Windows drive, lower-cased) or "//server/share" (UNC, lower-cased).
    root: String,
    windows: bool,
    parts: Vec<String>,
}

fn split(p: &Path) -> Split {
    let plain = crate::paths::strip_windows_verbatim(p);
    let s = plain.to_string_lossy().into_owned();
    let b = s.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    // Windows paths use `\` (or `/`) and start with a drive, `\\` or the verbatim prefix.
    let windows = cfg!(windows) || drive || s.starts_with(r"\\");
    let text = if windows { s.replace('\\', "/") } else { s };
    let (root, rest) = if drive {
        (text[..2].to_ascii_lowercase(), &text[2..])
    } else if windows && text.starts_with("//") {
        let body = text.trim_start_matches('/');
        let mut it = body.splitn(3, '/');
        let server = it.next().unwrap_or("");
        let share = it.next().unwrap_or("");
        let rest_start = text.len() - it.next().map(|r| r.len()).unwrap_or(0);
        (format!("//{server}/{share}").to_ascii_lowercase(), &text[rest_start.min(text.len())..])
    } else if text.starts_with('/') {
        ("/".to_string(), text.as_str())
    } else {
        (String::new(), text.as_str())
    };
    let mut parts: Vec<String> = Vec::new();
    for part in rest.split(if windows { '/' } else { std::path::MAIN_SEPARATOR }) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|l| l != "..") {
                    parts.pop();
                } else if root.is_empty() {
                    parts.push("..".into());
                }
            }
            other => parts.push(other.to_string()),
        }
    }
    Split { root, windows, parts }
}

/// `target` relative to `base` (both absolute); None when they are on different drives or shares.
/// Windows verbatim prefixes (`\\?\`) are ignored, so `\\?\C:\Music\a.flac` relative to
/// `C:\Lists` is `../Music/a.flac`. The result always uses `/` separators.
pub fn relative_to(target: &Path, base: &Path) -> Option<PathBuf> {
    let (t, b) = (split(target), split(base));
    if t.root != b.root {
        return None;
    }
    // Windows compares names without caring about upper or lower case.
    let same = |x: &String, y: &String| if t.windows { x.to_lowercase() == y.to_lowercase() } else { x == y };
    let common = t.parts.iter().zip(&b.parts).take_while(|(x, y)| same(x, y)).count();
    let mut out: Vec<String> = vec!["..".to_string(); b.parts.len() - common];
    out.extend(t.parts[common..].iter().cloned());
    if out.is_empty() {
        out.push(".".to_string());
    }
    Some(PathBuf::from(out.join("/")))
}

/// A path as written in an .m3u8 file: no Windows verbatim prefix, `/` separators.
pub fn portable_text(p: &Path) -> String {
    let plain = crate::paths::strip_windows_verbatim(p);
    let s = plain.to_string_lossy().into_owned();
    let b = s.as_bytes();
    let drive = b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':';
    if cfg!(windows) || drive || s.starts_with(r"\\") { s.replace('\\', "/") } else { s }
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
            _ => Path::new(&portable_text(it.path)).file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(),
        };
        s.push_str(&format!("#EXTINF:{dur},{label}\n"));
        let line = match if relative { relative_to(it.path, base_dir) } else { None } {
            Some(rel) => rel.to_string_lossy().into_owned(),
            None => portable_text(it.path),
        };
        s.push_str(&line);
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
        assert!(text.contains("../Björk/Homogenic/01 Hunter.flac"), "{text}");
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
    fn windows_verbatim_paths_give_clean_relative_forward_slash_entries() {
        use crate::paths::strip_windows_verbatim;
        // Stripping the verbatim prefix, on any operating system.
        assert_eq!(strip_windows_verbatim(Path::new(r"\\?\C:\Music\Tribe\Album\3.flac")), PathBuf::from(r"C:\Music\Tribe\Album\3.flac"));
        assert_eq!(strip_windows_verbatim(Path::new(r"\\?\UNC\nas\media\Music\a.flac")), PathBuf::from(r"\\nas\media\Music\a.flac"));
        assert_eq!(strip_windows_verbatim(Path::new(r"C:\Music\a.flac")), PathBuf::from(r"C:\Music\a.flac"));
        assert_eq!(strip_windows_verbatim(Path::new("/music/a.flac")), PathBuf::from("/music/a.flac"));
        assert_eq!(strip_windows_verbatim(Path::new(r"\\?\Volume{1234}\a.flac")), PathBuf::from(r"\\?\Volume{1234}\a.flac"));

        // The Windows bug: library paths stored as `\\?\C:\...`, export folder plain `C:\...`.
        let target = Path::new(r"\\?\C:\Users\Tribe\Music\Tribe\Album\3.flac");
        let base = Path::new(r"C:\Users\Tribe\Lists");
        assert_eq!(relative_to(target, base).unwrap(), PathBuf::from("../Music/Tribe/Album/3.flac"));
        // Both verbatim, mixed separators, and a lower-case drive letter.
        assert_eq!(relative_to(Path::new(r"\\?\c:\Users\Tribe\Music/Tribe\Album\3.flac"), Path::new(r"\\?\C:\Users\Tribe\Lists")).unwrap(), PathBuf::from("../Music/Tribe/Album/3.flac"));
        // UNC shares, verbatim or not.
        assert_eq!(relative_to(Path::new(r"\\?\UNC\nas\media\Music\Tribe\3.flac"), Path::new(r"\\nas\media\Lists")).unwrap(), PathBuf::from("../Music/Tribe/3.flac"));
        assert_eq!(relative_to(Path::new(r"\\nas\media\Music\3.flac"), Path::new(r"\\?\UNC\nas\media\Lists\Deep")).unwrap(), PathBuf::from("../../Music/3.flac"));
        // Different drives or shares: no relative path.
        assert!(relative_to(Path::new(r"\\?\D:\Music\3.flac"), base).is_none());
        assert!(relative_to(Path::new(r"\\other\media\3.flac"), Path::new(r"\\nas\media\Lists")).is_none());
        // A subfolder of the playlist folder.
        assert_eq!(relative_to(Path::new(r"\\?\C:\Users\Tribe\Lists\Local\x.mp3"), base).unwrap(), PathBuf::from("Local/x.mp3"));

        // Whole export: every entry is relative with `/`, never `\\?\\` or `\\`.
        let t2 = PathBuf::from(r"\\?\UNC\nas\media\Music\b.flac");
        let items = [
            WriteItem { path: target, duration_ms: Some(1000), artist: Some("Tribe"), title: Some("Three") },
            WriteItem { path: &t2, duration_ms: None, artist: None, title: None },
        ];
        let text = write(&items, base, true);
        assert_eq!(text, "#EXTM3U\n#EXTINF:1,Tribe - Three\n../Music/Tribe/Album/3.flac\n#EXTINF:-1,b\n//nas/media/Music/b.flac\n");
        let abs = write(&items[..1], base, false);
        assert!(abs.ends_with("\nC:/Users/Tribe/Music/Tribe/Album/3.flac\n"), "{abs}");
        // The relative entry reads back to the plain Windows path.
        let back = parse(&text, base);
        assert_eq!(back[0].raw, "../Music/Tribe/Album/3.flac");
    }

    #[test]
    fn tolerant_parsing() {
        let text = "\u{feff}#EXTM3U\r\n#PLAYLIST:x\r\n#EXTINF:12.6 tvg-id=\"a\",Name\r\nsub\\song.mp3\r\n\r\nfile:///music/x.flac\n";
        let e = parse(text, Path::new("/pl"));
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].duration_s, Some(13));
        assert_eq!(e[0].path, PathBuf::from("/pl/sub/song.mp3"));
        assert_eq!(e[1].path, PathBuf::from("/music/x.flac"));
        let win_uri = parse("file:///C:/Music/One%20Song.flac\n", Path::new("/pl"));
        assert_eq!(win_uri.len(), 1);
        assert_eq!(win_uri[0].path, PathBuf::from(if cfg!(windows) { r"C:\Music\One Song.flac" } else { "C:/Music/One Song.flac" }));
        assert_eq!(relative_to(Path::new("/a/b/c.mp3"), Path::new("/a/d")).unwrap(), PathBuf::from("../b/c.mp3"));
    }
}
