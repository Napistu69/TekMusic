//! tekmusic-core: everything TekMusic does that is not drawing pixels.
//! The desktop app (src-tauri) and the command-line tool (tekmusic-cli) are thin layers on top.

pub mod art;
pub mod db;
pub mod diagnose;
pub mod linked_names;
pub mod lrc;
pub mod m3u;
pub mod paths;
pub mod queue;
pub mod rgscan;
pub mod scanner;
pub mod settings;
pub mod sortkey;
pub mod tags;

pub use tekaudio_core as audio;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_URL: &str = "https://github.com/Napistu69/TekMusic";
pub const OVERSEER_URL: &str = "https://overseer.ae";

/// File extensions the scanner picks up.
pub const AUDIO_EXTENSIONS: [&str; 12] = ["flac", "mp3", "ogg", "oga", "opus", "wav", "aif", "aiff", "m4a", "mp4", "aac", "caf"];

pub fn is_audio_file(p: &std::path::Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| AUDIO_EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}
