//! Album art: the picture embedded in the file first, then cover/folder/front/album .jpg/.png/.webp
//! in the album folder. Stored by content hash; thumbnails (64, 128, 256, 512 px, WebP) are made on
//! first use and cached on disk. The UI loads them through TekMusic's own local URI scheme.

use std::path::{Path, PathBuf};

use crate::db::Library;

pub const THUMB_SIZES: [u32; 4] = [64, 128, 256, 512];
pub const FOLDER_NAMES: [&str; 4] = ["cover", "folder", "front", "album"];
pub const FOLDER_EXTS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

pub struct ArtCache {
    pub dir: PathBuf,
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// A folder image next to the track, if any.
pub fn folder_image(track: &Path) -> Option<PathBuf> {
    let dir = track.parent()?;
    let entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    for name in FOLDER_NAMES {
        for p in &entries {
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");
            if stem.eq_ignore_ascii_case(name) && FOLDER_EXTS.iter().any(|x| x.eq_ignore_ascii_case(ext)) {
                return Some(p.clone());
            }
        }
    }
    None
}

impl ArtCache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn orig_path(&self, hash: &str) -> PathBuf {
        self.dir.join(hash).join("orig.bin")
    }

    /// Finds, stores and links the art for one track. Returns the hash (hex).
    pub fn ensure_for_track(&self, lib: &Library, track_id: i64) -> Result<Option<String>, String> {
        let Some(t) = lib.track(track_id)? else { return Ok(None) };
        if let Some(h) = &t.art {
            if self.orig_path(h).exists() {
                return Ok(Some(h.clone()));
            }
        }
        let path = t.file();
        let (bytes, source) = match crate::tags::read_picture(&path) {
            Some((b, _)) => (b, "embedded"),
            None => match folder_image(&path).and_then(|p| std::fs::read(p).ok()) {
                Some(b) => (b, "folder"),
                None => return Ok(None),
            },
        };
        let img = image::load_from_memory(&bytes).map_err(|e| format!("album art could not be read: {e}"))?;
        let hash = blake3::hash(&bytes);
        let h = hex(&hash.as_bytes()[..16]);
        let dir = self.dir.join(&h);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        if !self.orig_path(&h).exists() {
            std::fs::write(self.orig_path(&h), &bytes).map_err(|e| e.to_string())?;
        }
        lib.set_track_art(track_id, &hash.as_bytes()[..16], img.width(), img.height(), source)?;
        Ok(Some(h))
    }

    /// A WebP thumbnail (made once, then read from the cache). `size` is rounded up to a
    /// standard size; 0 = original bytes.
    pub fn thumbnail(&self, hash: &str, size: u32) -> Result<(Vec<u8>, &'static str), String> {
        if unhex(hash).is_none() {
            return Err("bad art id".into());
        }
        let orig = self.orig_path(hash);
        if size == 0 {
            let b = std::fs::read(&orig).map_err(|e| e.to_string())?;
            let mime = match image::guess_format(&b) {
                Ok(image::ImageFormat::Png) => "image/png",
                Ok(image::ImageFormat::WebP) => "image/webp",
                _ => "image/jpeg",
            };
            return Ok((b, mime));
        }
        let size = *THUMB_SIZES.iter().find(|s| **s >= size).unwrap_or(&512);
        let thumb = self.dir.join(hash).join(format!("{size}.webp"));
        if let Ok(b) = std::fs::read(&thumb) {
            return Ok((b, "image/webp"));
        }
        let b = std::fs::read(&orig).map_err(|e| e.to_string())?;
        let img = image::load_from_memory(&b).map_err(|e| e.to_string())?;
        let small = img.thumbnail(size, size).to_rgba8();
        let mut out = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut out)
            .encode(small.as_raw(), small.width(), small.height(), image::ExtendedColorType::Rgba8)
            .map_err(|e| e.to_string())?;
        let _ = std::fs::write(&thumb, &out);
        Ok((out, "image/webp"))
    }
}
