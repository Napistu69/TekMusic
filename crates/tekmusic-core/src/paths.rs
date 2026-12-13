//! Where TekMusic keeps its data.
//! Portable mode: a file named `portable` next to TekMusic.exe -> data lives in `.\data`.
//! Otherwise: %APPDATA%\TekTribe\TekMusic on Windows (XDG data dir elsewhere).
//! Your music files are never copied or moved; only the library database, settings and the
//! album-art thumbnail cache live here.

use std::path::{Path, PathBuf};

/// Removes the Windows "verbatim" prefix that `canonicalize` adds:
/// `\\?\C:\Music` -> `C:\Music`, `\\?\UNC\server\share\Music` -> `\\server\share\Music`.
/// Works on the text, so it behaves the same on every operating system (and in tests on Linux).
/// Other paths are returned unchanged.
pub fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.get(..4).is_some_and(|p| p.eq_ignore_ascii_case(r"UNC\")) {
            return PathBuf::from(format!(r"\\{}", &rest[4..]));
        }
        // Only a drive path (`C:\...`) is safe to shorten; leave other verbatim forms alone.
        let b = rest.as_bytes();
        if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataPaths {
    pub root: PathBuf,
    pub db: PathBuf,
    pub settings: PathBuf,
    pub art_cache: PathBuf,
    pub portable: bool,
}

impl DataPaths {
    pub fn in_dir(root: PathBuf, portable: bool) -> Self {
        Self { db: root.join("library.sqlite"), settings: root.join("settings.json"), art_cache: root.join("cache").join("art"), root, portable }
    }

    /// Resolves the data folder for an executable at `exe_dir`.
    pub fn resolve(exe_dir: Option<&Path>) -> Self {
        if let Some(dir) = exe_dir {
            if dir.join("portable").exists() {
                return Self::in_dir(dir.join("data"), true);
            }
        }
        Self::in_dir(default_root(), false)
    }

    /// For the running program (looks next to the current exe).
    pub fn for_current_exe() -> Self {
        let exe = std::env::current_exe().ok();
        Self::resolve(exe.as_deref().and_then(|p| p.parent()))
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(&self.art_cache)
    }
}

fn default_root() -> PathBuf {
    if cfg!(windows) {
        if let Some(a) = std::env::var_os("APPDATA") {
            return PathBuf::from(a).join("TekTribe").join("TekMusic");
        }
    }
    if let Some(x) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(x).join("TekTribe").join("TekMusic");
    }
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(h).join(".local").join("share").join("TekTribe").join("TekMusic");
    }
    std::env::temp_dir().join("TekTribe").join("TekMusic")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_marker_switches_to_local_data_folder() {
        let d = tempfile::tempdir().unwrap();
        let p = DataPaths::resolve(Some(d.path()));
        assert!(!p.portable);
        std::fs::write(d.path().join("portable"), b"").unwrap();
        let p = DataPaths::resolve(Some(d.path()));
        assert!(p.portable);
        assert_eq!(p.root, d.path().join("data"));
        assert_eq!(p.db, d.path().join("data").join("library.sqlite"));
        p.ensure().unwrap();
        assert!(p.art_cache.is_dir());
    }
}
