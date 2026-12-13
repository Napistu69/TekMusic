//! The library database: one SQLite file (WAL), FTS5 search, schema from the TekMusic brief.
//! User data (play counts, ratings, playlists) is never derived from tags, so a rescan cannot
//! destroy it. Files that vanish are marked missing, not deleted.

use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::sortkey::{fold, sort_key};

pub type Result<T> = std::result::Result<T, String>;

fn e<E: std::fmt::Display>(err: E) -> String {
    err.to_string()
}

pub const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS roots (
  id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE, enabled INTEGER NOT NULL DEFAULT 1,
  last_scan_at INTEGER);
CREATE TABLE IF NOT EXISTS artists (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, sort_key TEXT NOT NULL, mbid TEXT);
CREATE UNIQUE INDEX IF NOT EXISTS artists_name ON artists(sort_key, name);
CREATE TABLE IF NOT EXISTS albums (
  id INTEGER PRIMARY KEY, title TEXT NOT NULL, sort_key TEXT NOT NULL,
  album_artist_id INTEGER REFERENCES artists(id), year INTEGER,
  art_id INTEGER, track_count INTEGER NOT NULL DEFAULT 0, duration_ms INTEGER NOT NULL DEFAULT 0,
  is_compilation INTEGER NOT NULL DEFAULT 0, added_at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS albums_artist ON albums(album_artist_id, year, sort_key);
CREATE INDEX IF NOT EXISTS albums_sort ON albums(sort_key);
CREATE INDEX IF NOT EXISTS albums_added ON albums(added_at DESC);
CREATE TABLE IF NOT EXISTS tracks (
  id INTEGER PRIMARY KEY,
  root_id INTEGER NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  rel_path TEXT NOT NULL,
  size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL, quick_hash BLOB,
  title TEXT NOT NULL, title_sort TEXT NOT NULL,
  album_id INTEGER REFERENCES albums(id), artist_id INTEGER REFERENCES artists(id),
  disc_no INTEGER NOT NULL DEFAULT 1, track_no INTEGER NOT NULL DEFAULT 0, year INTEGER, genre TEXT,
  duration_ms INTEGER NOT NULL, codec TEXT NOT NULL, container TEXT NOT NULL,
  sample_rate INTEGER, bit_depth INTEGER, channels INTEGER, bitrate_kbps INTEGER, lossless INTEGER NOT NULL,
  rg_track_gain REAL, rg_track_peak REAL, rg_album_gain REAL, rg_album_peak REAL,
  rg_source TEXT,
  gapless_delay INTEGER, gapless_padding INTEGER,
  art_id INTEGER, has_lrc INTEGER NOT NULL DEFAULT 0, has_embedded_lyrics INTEGER NOT NULL DEFAULT 0,
  play_count INTEGER NOT NULL DEFAULT 0, last_played INTEGER, rating INTEGER,
  added_at INTEGER NOT NULL, scanned_at INTEGER NOT NULL, missing INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL DEFAULT 'local',
  lyrics_offset_ms INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS tracks_path ON tracks(root_id, rel_path);
CREATE INDEX IF NOT EXISTS tracks_album ON tracks(album_id, disc_no, track_no);
CREATE INDEX IF NOT EXISTS tracks_artist ON tracks(artist_id, title_sort);
CREATE INDEX IF NOT EXISTS tracks_title ON tracks(title_sort);
CREATE INDEX IF NOT EXISTS tracks_added ON tracks(added_at DESC);
CREATE INDEX IF NOT EXISTS tracks_hash ON tracks(quick_hash);
CREATE TABLE IF NOT EXISTS art (id INTEGER PRIMARY KEY, hash BLOB NOT NULL UNIQUE, width INTEGER, height INTEGER, source TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS playlists (id INTEGER PRIMARY KEY, name TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, m3u8_path TEXT);
CREATE TABLE IF NOT EXISTS playlist_items (playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE, pos INTEGER NOT NULL, track_id INTEGER REFERENCES tracks(id) ON DELETE SET NULL, raw_path TEXT, PRIMARY KEY(playlist_id,pos)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS queue (pos INTEGER PRIMARY KEY, track_id INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS eq_presets (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, preamp_db REAL NOT NULL, bands_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
CREATE VIRTUAL TABLE IF NOT EXISTS search USING fts5(
  title, artist, album, album_artist, genre, path,
  content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2', prefix='2 3 4');
"#;

/// What the scanner hands over for one file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackRecord {
    pub root_id: i64,
    pub rel_path: String,
    pub size: i64,
    pub mtime_ns: i64,
    pub quick_hash: Option<Vec<u8>>,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub disc_no: i64,
    pub track_no: i64,
    pub duration_ms: i64,
    pub codec: String,
    pub container: String,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub channels: Option<i64>,
    pub bitrate_kbps: Option<i64>,
    pub lossless: bool,
    pub rg_track_gain: Option<f64>,
    pub rg_track_peak: Option<f64>,
    pub rg_album_gain: Option<f64>,
    pub rg_album_peak: Option<f64>,
    pub rg_source: Option<String>,
    pub gapless_delay: Option<i64>,
    pub gapless_padding: Option<i64>,
    pub has_lrc: bool,
    pub has_embedded_lyrics: bool,
    pub is_compilation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrackRow {
    pub id: i64,
    pub path: String,
    pub rel_path: String,
    pub root_id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub album_id: Option<i64>,
    pub artist_id: Option<i64>,
    pub disc_no: i64,
    pub track_no: i64,
    pub year: Option<i64>,
    pub genre: Option<String>,
    pub duration_ms: i64,
    pub codec: String,
    pub container: String,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub channels: Option<i64>,
    pub bitrate_kbps: Option<i64>,
    pub lossless: bool,
    pub rg_track_gain: Option<f64>,
    pub rg_track_peak: Option<f64>,
    pub rg_album_gain: Option<f64>,
    pub rg_album_peak: Option<f64>,
    pub rg_source: Option<String>,
    pub art: Option<String>,
    pub has_lrc: bool,
    pub has_embedded_lyrics: bool,
    pub play_count: i64,
    pub last_played: Option<i64>,
    pub rating: Option<i64>,
    pub missing: bool,
    pub lyrics_offset_ms: i64,
}

impl TrackRow {
    pub fn gain_info(&self) -> tekaudio_core::GainInfo {
        tekaudio_core::GainInfo { track_gain: self.rg_track_gain, track_peak: self.rg_track_peak, album_gain: self.rg_album_gain, album_peak: self.rg_album_peak }
    }
    pub fn file(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRow {
    pub id: i64,
    pub title: String,
    pub album_artist: String,
    pub album_artist_id: Option<i64>,
    pub year: Option<i64>,
    pub track_count: i64,
    pub duration_ms: i64,
    pub art: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRow {
    pub id: i64,
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RootRow {
    pub id: i64,
    pub path: String,
    pub enabled: bool,
    pub last_scan_at: Option<i64>,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistRow {
    pub id: i64,
    pub name: String,
    pub count: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub pos: i64,
    pub track: Option<TrackRow>,
    pub raw_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FolderListing {
    pub root_id: i64,
    pub prefix: String,
    pub dirs: Vec<String>,
    pub tracks: Vec<TrackRow>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub tracks: i64,
    pub albums: i64,
    pub artists: i64,
    pub missing: i64,
    pub duration_ms: i64,
    pub roots: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrackSort {
    Title,
    Artist,
    Album,
    Added,
    Duration,
    Year,
    Plays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AlbumSort {
    Title,
    Artist,
    Year,
    Added,
}

const TRACK_SELECT: &str = "SELECT t.id, r.path, t.rel_path, t.root_id, t.title, ar.name, al.title, aa.name, t.album_id, t.artist_id,
  t.disc_no, t.track_no, t.year, t.genre, t.duration_ms, t.codec, t.container, t.sample_rate, t.bit_depth, t.channels,
  t.bitrate_kbps, t.lossless, t.rg_track_gain, t.rg_track_peak, t.rg_album_gain, t.rg_album_peak, t.rg_source,
  hex(art.hash), t.has_lrc, t.has_embedded_lyrics, t.play_count, t.last_played, t.rating, t.missing, t.lyrics_offset_ms
  FROM tracks t
  JOIN roots r ON r.id = t.root_id
  LEFT JOIN artists ar ON ar.id = t.artist_id
  LEFT JOIN albums al ON al.id = t.album_id
  LEFT JOIN artists aa ON aa.id = al.album_artist_id
  LEFT JOIN art ON art.id = COALESCE(t.art_id, al.art_id)";

pub fn join_path(root: &str, rel: &str) -> PathBuf {
    let mut p = PathBuf::from(root);
    for part in rel.split('/') {
        if !part.is_empty() {
            p.push(part);
        }
    }
    p
}

fn track_from_row(r: &Row) -> rusqlite::Result<TrackRow> {
    let root: String = r.get(1)?;
    let rel: String = r.get(2)?;
    Ok(TrackRow {
        id: r.get(0)?,
        path: join_path(&root, &rel).to_string_lossy().to_string(),
        rel_path: rel,
        root_id: r.get(3)?,
        title: r.get(4)?,
        artist: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
        album: r.get::<_, Option<String>>(6)?.unwrap_or_default(),
        album_artist: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
        album_id: r.get(8)?,
        artist_id: r.get(9)?,
        disc_no: r.get(10)?,
        track_no: r.get(11)?,
        year: r.get(12)?,
        genre: r.get(13)?,
        duration_ms: r.get(14)?,
        codec: r.get(15)?,
        container: r.get(16)?,
        sample_rate: r.get(17)?,
        bit_depth: r.get(18)?,
        channels: r.get(19)?,
        bitrate_kbps: r.get(20)?,
        lossless: r.get::<_, i64>(21)? != 0,
        rg_track_gain: r.get(22)?,
        rg_track_peak: r.get(23)?,
        rg_album_gain: r.get(24)?,
        rg_album_peak: r.get(25)?,
        rg_source: r.get(26)?,
        art: r.get::<_, Option<String>>(27)?.map(|h| h.to_lowercase()),
        has_lrc: r.get::<_, i64>(28)? != 0,
        has_embedded_lyrics: r.get::<_, i64>(29)? != 0,
        play_count: r.get(30)?,
        last_played: r.get(31)?,
        rating: r.get(32)?,
        missing: r.get::<_, i64>(33)? != 0,
        lyrics_offset_ms: r.get(34)?,
    })
}

/// Turns what the user typed into an FTS5 query: every word must match, as a prefix,
/// accents ignored ("cafe bj" finds "Café" by "Björk").
pub fn fts_query(input: &str) -> Option<String> {
    let folded = fold(input);
    let words: Vec<String> = folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(12)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

pub struct Library {
    pub conn: Connection,
}

impl Library {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(e)?;
        }
        let conn = Connection::open(path).map_err(e)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA busy_timeout=5000;").map_err(e)?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(e)?;
        if v > SCHEMA_VERSION {
            return Err(format!("this library was made by a newer TekMusic (schema {v}); please update TekMusic"));
        }
        conn.execute_batch(SCHEMA).map_err(e)?;
        conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION}")).map_err(e)?;
        Ok(Self { conn })
    }

    /// True when this SQLite has FTS5 compiled in (the bundled one always does).
    pub fn has_fts5(&self) -> bool {
        self.conn.query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| r.get::<_, i64>(0)).unwrap_or(0) == 1
    }

    pub fn sqlite_version(&self) -> String {
        self.conn.query_row("SELECT sqlite_version()", [], |r| r.get(0)).unwrap_or_default()
    }

    // ---------- roots ----------

    pub fn add_root(&self, path: &Path) -> Result<i64> {
        let abs = std::path::absolute(path).map_err(e)?;
        let s = abs.to_string_lossy().trim_end_matches(['/', '\\']).to_string();
        let s = if s.is_empty() { abs.to_string_lossy().to_string() } else { s };
        self.conn.execute("INSERT OR IGNORE INTO roots(path) VALUES (?1)", params![s]).map_err(e)?;
        self.conn.query_row("SELECT id FROM roots WHERE path = ?1", params![s], |r| r.get(0)).map_err(e)
    }

    pub fn remove_root(&self, id: i64) -> Result<()> {
        let ids: Vec<i64> = {
            let mut st = self.conn.prepare("SELECT id FROM tracks WHERE root_id = ?1").map_err(e)?;
            let v = st.query_map(params![id], |r| r.get(0)).map_err(e)?.filter_map(|x| x.ok()).collect();
            v
        };
        let tx = self.conn.unchecked_transaction().map_err(e)?;
        for t in ids {
            tx.execute("DELETE FROM search WHERE rowid = ?1", params![t]).map_err(e)?;
        }
        tx.execute("DELETE FROM tracks WHERE root_id = ?1", params![id]).map_err(e)?;
        tx.execute("DELETE FROM roots WHERE id = ?1", params![id]).map_err(e)?;
        tx.commit().map_err(e)?;
        self.refresh_aggregates()
    }

    pub fn roots(&self) -> Result<Vec<RootRow>> {
        let mut st = self
            .conn
            .prepare("SELECT r.id, r.path, r.enabled, r.last_scan_at, (SELECT count(*) FROM tracks t WHERE t.root_id = r.id AND t.missing = 0) FROM roots r ORDER BY r.path")
            .map_err(e)?;
        let v = st
            .query_map([], |r| Ok(RootRow { id: r.get(0)?, path: r.get(1)?, enabled: r.get::<_, i64>(2)? != 0, last_scan_at: r.get(3)?, track_count: r.get(4)? }))
            .map_err(e)?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    }

    pub fn mark_root_scanned(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE roots SET last_scan_at = ?2 WHERE id = ?1", params![id, crate::now_secs()]).map_err(e)?;
        Ok(())
    }

    // ---------- writing tracks ----------

    fn artist_id(&self, name: &str) -> Result<i64> {
        let key = sort_key(name);
        if let Some(id) = self.conn.query_row("SELECT id FROM artists WHERE sort_key = ?1 AND name = ?2", params![key, name], |r| r.get(0)).optional().map_err(e)? {
            return Ok(id);
        }
        self.conn.execute("INSERT INTO artists(name, sort_key) VALUES (?1, ?2)", params![name, key]).map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }

    fn album_id(&self, title: &str, album_artist: Option<i64>, year: Option<i64>, compilation: bool) -> Result<i64> {
        let key = sort_key(title);
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM albums WHERE sort_key = ?1 AND title = ?2 AND album_artist_id IS ?3", params![key, title, album_artist], |r| r.get(0))
            .optional()
            .map_err(e)?
        {
            if year.is_some() {
                self.conn.execute("UPDATE albums SET year = COALESCE(year, ?2) WHERE id = ?1", params![id, year]).map_err(e)?;
            }
            return Ok(id);
        }
        self.conn
            .execute(
                "INSERT INTO albums(title, sort_key, album_artist_id, year, is_compilation, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![title, key, album_artist, year, compilation as i64, crate::now_secs()],
            )
            .map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Inserts or updates one track and its search row. Returns (track id, was it new).
    /// Call inside a transaction for speed (see `write_batch`).
    pub fn upsert_track(&self, t: &TrackRecord) -> Result<(i64, bool)> {
        let artist_name = t.artist.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("Unknown Artist");
        let artist = self.artist_id(artist_name)?;
        let aa_name = t.album_artist.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or(artist_name);
        let album_artist = self.artist_id(aa_name)?;
        let album_title = t.album.as_deref().filter(|s| !s.trim().is_empty()).unwrap_or("Unknown Album");
        let album = self.album_id(album_title, Some(album_artist), t.year, t.is_compilation)?;
        let now = crate::now_secs();
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM tracks WHERE root_id = ?1 AND rel_path = ?2", params![t.root_id, t.rel_path], |r| r.get(0))
            .optional()
            .map_err(e)?;
        let title_sort = sort_key(&t.title);
        let id = match existing {
            Some(id) => {
                self.conn
                    .execute(
                        "UPDATE tracks SET size=?2, mtime_ns=?3, quick_hash=?4, title=?5, title_sort=?6, album_id=?7, artist_id=?8, disc_no=?9, track_no=?10,
                         year=?11, genre=?12, duration_ms=?13, codec=?14, container=?15, sample_rate=?16, bit_depth=?17, channels=?18, bitrate_kbps=?19,
                         lossless=?20, gapless_delay=?21, gapless_padding=?22, has_lrc=?23, has_embedded_lyrics=?24, scanned_at=?25, missing=0,
                         rg_track_gain = CASE WHEN rg_source = 'scan' THEN rg_track_gain ELSE ?26 END,
                         rg_track_peak = CASE WHEN rg_source = 'scan' THEN rg_track_peak ELSE ?27 END,
                         rg_album_gain = CASE WHEN rg_source = 'scan' THEN rg_album_gain ELSE ?28 END,
                         rg_album_peak = CASE WHEN rg_source = 'scan' THEN rg_album_peak ELSE ?29 END,
                         rg_source = CASE WHEN rg_source = 'scan' THEN rg_source ELSE ?30 END,
                         art_id = NULL
                         WHERE id = ?1",
                        params![
                            id, t.size, t.mtime_ns, t.quick_hash, t.title, title_sort, album, artist, t.disc_no, t.track_no, t.year, t.genre, t.duration_ms,
                            t.codec, t.container, t.sample_rate, t.bit_depth, t.channels, t.bitrate_kbps, t.lossless as i64, t.gapless_delay,
                            t.gapless_padding, t.has_lrc as i64, t.has_embedded_lyrics as i64, now, t.rg_track_gain, t.rg_track_peak,
                            t.rg_album_gain, t.rg_album_peak, t.rg_source
                        ],
                    )
                    .map_err(e)?;
                self.conn.execute("DELETE FROM search WHERE rowid = ?1", params![id]).map_err(e)?;
                id
            }
            None => {
                self.conn
                    .execute(
                        "INSERT INTO tracks(root_id, rel_path, size, mtime_ns, quick_hash, title, title_sort, album_id, artist_id, disc_no, track_no,
                         year, genre, duration_ms, codec, container, sample_rate, bit_depth, channels, bitrate_kbps, lossless, rg_track_gain,
                         rg_track_peak, rg_album_gain, rg_album_peak, rg_source, gapless_delay, gapless_padding, has_lrc, has_embedded_lyrics,
                         added_at, scanned_at)
                         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?31)",
                        params![
                            t.root_id, t.rel_path, t.size, t.mtime_ns, t.quick_hash, t.title, title_sort, album, artist, t.disc_no, t.track_no, t.year,
                            t.genre, t.duration_ms, t.codec, t.container, t.sample_rate, t.bit_depth, t.channels, t.bitrate_kbps, t.lossless as i64,
                            t.rg_track_gain, t.rg_track_peak, t.rg_album_gain, t.rg_album_peak, t.rg_source, t.gapless_delay, t.gapless_padding,
                            t.has_lrc as i64, t.has_embedded_lyrics as i64, now
                        ],
                    )
                    .map_err(e)?;
                self.conn.last_insert_rowid()
            }
        };
        self.conn
            .execute(
                "INSERT INTO search(rowid, title, artist, album, album_artist, genre, path) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, t.title, artist_name, album_title, aa_name, t.genre.clone().unwrap_or_default(), t.rel_path.replace('/', " ")],
            )
            .map_err(e)?;
        Ok((id, existing.is_none()))
    }

    /// Runs `f` in one transaction (bulk scans: tens of thousands of rows per second).
    pub fn write_batch<T>(&self, f: impl FnOnce(&Library) -> Result<T>) -> Result<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE").map_err(e)?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT").map_err(e)?;
                Ok(v)
            }
            Err(err) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(err)
            }
        }
    }

    /// Recounts album sizes and lengths; drops albums and artists left with no tracks.
    pub fn refresh_aggregates(&self) -> Result<()> {
        self.conn
            .execute_batch(
                "UPDATE albums SET track_count = (SELECT count(*) FROM tracks t WHERE t.album_id = albums.id AND t.missing = 0),
                    duration_ms = COALESCE((SELECT sum(duration_ms) FROM tracks t WHERE t.album_id = albums.id AND t.missing = 0), 0);
                 DELETE FROM albums WHERE NOT EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = albums.id);
                 DELETE FROM artists WHERE NOT EXISTS (SELECT 1 FROM tracks t WHERE t.artist_id = artists.id)
                    AND NOT EXISTS (SELECT 1 FROM albums a WHERE a.album_artist_id = artists.id);",
            )
            .map_err(e)
    }

    /// (id, size, mtime_ns, missing) for every track under a root, keyed by rel_path.
    pub fn known_files(&self, root_id: i64) -> Result<std::collections::HashMap<String, (i64, i64, i64, bool)>> {
        let mut st = self.conn.prepare("SELECT rel_path, id, size, mtime_ns, missing FROM tracks WHERE root_id = ?1").map_err(e)?;
        let v = st
            .query_map(params![root_id], |r| Ok((r.get::<_, String>(0)?, (r.get(1)?, r.get(2)?, r.get(3)?, r.get::<_, i64>(4)? != 0))))
            .map_err(e)?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    }

    pub fn mark_missing(&self, ids: &[i64]) -> Result<()> {
        for id in ids {
            self.conn.execute("UPDATE tracks SET missing = 1 WHERE id = ?1", params![id]).map_err(e)?;
        }
        Ok(())
    }

    /// A missing track with this quick hash and size (the file was moved or renamed).
    pub fn find_moved(&self, hash: &[u8], size: i64) -> Result<Option<i64>> {
        self.conn
            .query_row("SELECT id FROM tracks WHERE quick_hash = ?1 AND size = ?2 AND missing = 1 LIMIT 1", params![hash, size], |r| r.get(0))
            .optional()
            .map_err(e)
    }

    pub fn relocate(&self, id: i64, root_id: i64, rel_path: &str) -> Result<()> {
        self.conn.execute("UPDATE tracks SET root_id = ?2, rel_path = ?3, missing = 0 WHERE id = ?1", params![id, root_id, rel_path]).map_err(e)?;
        Ok(())
    }

    // ---------- reading ----------

    pub fn track(&self, id: i64) -> Result<Option<TrackRow>> {
        self.conn.query_row(&format!("{TRACK_SELECT} WHERE t.id = ?1"), params![id], track_from_row).optional().map_err(e)
    }

    pub fn tracks_by_ids(&self, ids: &[i64]) -> Result<Vec<TrackRow>> {
        let mut st = self.conn.prepare_cached(&format!("{TRACK_SELECT} WHERE t.id = ?1")).map_err(e)?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(t) = st.query_row(params![id], track_from_row).optional().map_err(e)? {
                out.push(t);
            }
        }
        Ok(out)
    }

    pub fn find_track_by_path(&self, path: &Path) -> Result<Option<TrackRow>> {
        let abs = std::path::absolute(path).map_err(e)?;
        for root in self.roots()? {
            let rp = Path::new(&root.path);
            if let Ok(rel) = abs.strip_prefix(rp) {
                let rel = rel.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect::<Vec<_>>().join("/");
                let t = self
                    .conn
                    .query_row(&format!("{TRACK_SELECT} WHERE t.root_id = ?1 AND t.rel_path = ?2"), params![root.id, rel], track_from_row)
                    .optional()
                    .map_err(e)?;
                if t.is_some() {
                    return Ok(t);
                }
            }
        }
        Ok(None)
    }

    pub fn search(&self, input: &str, limit: usize) -> Result<Vec<TrackRow>> {
        let Some(q) = fts_query(input) else { return Ok(vec![]) };
        let sql = format!("{TRACK_SELECT} JOIN search ON search.rowid = t.id WHERE search MATCH ?1 AND t.missing = 0 ORDER BY search.rank LIMIT ?2");
        let mut st = self.conn.prepare_cached(&sql).map_err(e)?;
        let v = st.query_map(params![q, limit as i64], track_from_row).map_err(e)?.filter_map(|x| x.ok()).collect();
        Ok(v)
    }

    pub fn count_tracks(&self) -> Result<i64> {
        self.conn.query_row("SELECT count(*) FROM tracks WHERE missing = 0", [], |r| r.get(0)).map_err(e)
    }

    pub fn list_tracks(&self, sort: TrackSort, desc: bool, offset: usize, limit: usize) -> Result<Vec<TrackRow>> {
        let order = match sort {
            TrackSort::Title => "t.title_sort",
            TrackSort::Artist => "ar.sort_key, al.sort_key, t.disc_no, t.track_no",
            TrackSort::Album => "al.sort_key, t.disc_no, t.track_no",
            TrackSort::Added => "t.added_at",
            TrackSort::Duration => "t.duration_ms",
            TrackSort::Year => "t.year, al.sort_key, t.disc_no, t.track_no",
            TrackSort::Plays => "t.play_count",
        };
        let dir = if desc { "DESC" } else { "ASC" };
        let order = order.split(", ").map(|o| format!("{o} {dir}")).collect::<Vec<_>>().join(", ");
        let sql = format!("{TRACK_SELECT} WHERE t.missing = 0 ORDER BY {order}, t.id LIMIT ?1 OFFSET ?2");
        let mut st = self.conn.prepare_cached(&sql).map_err(e)?;
        let v = st.query_map(params![limit as i64, offset as i64], track_from_row).map_err(e)?.filter_map(|x| x.ok()).collect();
        Ok(v)
    }

    /// Every track id in a sort order (for "play all" / shuffle all).
    pub fn all_track_ids(&self, sort: TrackSort) -> Result<Vec<i64>> {
        Ok(self.list_tracks(sort, false, 0, usize::MAX >> 1)?.into_iter().map(|t| t.id).collect())
    }

    pub fn list_albums(&self, sort: AlbumSort, offset: usize, limit: usize) -> Result<Vec<AlbumRow>> {
        let order = match sort {
            AlbumSort::Title => "al.sort_key ASC",
            AlbumSort::Artist => "aa.sort_key ASC, al.year ASC, al.sort_key ASC",
            AlbumSort::Year => "al.year DESC, al.sort_key ASC",
            AlbumSort::Added => "al.added_at DESC",
        };
        let sql = format!(
            "SELECT al.id, al.title, aa.name, al.album_artist_id, al.year, al.track_count, al.duration_ms,
               (SELECT lower(hex(art.hash)) FROM art WHERE art.id = COALESCE(al.art_id, (SELECT t.art_id FROM tracks t WHERE t.album_id = al.id AND t.art_id IS NOT NULL LIMIT 1)))
             FROM albums al LEFT JOIN artists aa ON aa.id = al.album_artist_id
             WHERE al.track_count > 0 ORDER BY {order}, al.id LIMIT ?1 OFFSET ?2"
        );
        let mut st = self.conn.prepare_cached(&sql).map_err(e)?;
        let v = st
            .query_map(params![limit as i64, offset as i64], |r| {
                Ok(AlbumRow {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    album_artist: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    album_artist_id: r.get(3)?,
                    year: r.get(4)?,
                    track_count: r.get(5)?,
                    duration_ms: r.get(6)?,
                    art: r.get(7)?,
                })
            })
            .map_err(e)?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    }

    pub fn album_tracks(&self, album_id: i64) -> Result<Vec<TrackRow>> {
        let sql = format!("{TRACK_SELECT} WHERE t.album_id = ?1 AND t.missing = 0 ORDER BY t.disc_no, t.track_no, t.title_sort");
        let mut st = self.conn.prepare_cached(&sql).map_err(e)?;
        let v = st.query_map(params![album_id], track_from_row).map_err(e)?.filter_map(|x| x.ok()).collect();
        Ok(v)
    }

    pub fn list_artists(&self, offset: usize, limit: usize) -> Result<Vec<ArtistRow>> {
        let mut st = self
            .conn
            .prepare_cached(
                "SELECT a.id, a.name,
                   (SELECT count(DISTINCT t.album_id) FROM tracks t WHERE t.artist_id = a.id AND t.missing = 0),
                   (SELECT count(*) FROM tracks t WHERE t.artist_id = a.id AND t.missing = 0) AS n
                 FROM artists a WHERE n > 0 ORDER BY a.sort_key, a.id LIMIT ?1 OFFSET ?2",
            )
            .map_err(e)?;
        let v = st
            .query_map(params![limit as i64, offset as i64], |r| Ok(ArtistRow { id: r.get(0)?, name: r.get(1)?, album_count: r.get(2)?, track_count: r.get(3)? }))
            .map_err(e)?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    }

    pub fn artist_tracks(&self, artist_id: i64) -> Result<Vec<TrackRow>> {
        let sql = format!(
            "{TRACK_SELECT} WHERE (t.artist_id = ?1 OR al.album_artist_id = ?1) AND t.missing = 0 ORDER BY al.year, al.sort_key, t.disc_no, t.track_no"
        );
        let mut st = self.conn.prepare_cached(&sql).map_err(e)?;
        let v = st.query_map(params![artist_id], track_from_row).map_err(e)?.filter_map(|x| x.ok()).collect();
        Ok(v)
    }

    /// One folder level: sub-folders and the tracks directly inside.
    pub fn list_folder(&self, root_id: i64, prefix: &str) -> Result<FolderListing> {
        let prefix = prefix.trim_matches('/');
        let like = if prefix.is_empty() { "%".to_string() } else { format!("{}/%", prefix.replace('%', "\\%").replace('_', "\\_")) };
        let mut st = self.conn.prepare_cached("SELECT id, rel_path FROM tracks WHERE root_id = ?1 AND missing = 0 AND rel_path LIKE ?2 ESCAPE '\\'").map_err(e)?;
        let rows: Vec<(i64, String)> = st.query_map(params![root_id, like], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?.filter_map(|x| x.ok()).collect();
        let skip = if prefix.is_empty() { 0 } else { prefix.len() + 1 };
        let mut dirs = std::collections::BTreeSet::new();
        let mut ids = Vec::new();
        for (id, rel) in rows {
            let rest = &rel[skip.min(rel.len())..];
            match rest.split_once('/') {
                Some((d, _)) => {
                    dirs.insert(d.to_string());
                }
                None => ids.push(id),
            }
        }
        let mut tracks = self.tracks_by_ids(&ids)?;
        tracks.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
        let mut dirs: Vec<String> = dirs.into_iter().collect();
        dirs.sort_by_key(|d| sort_key(d));
        Ok(FolderListing { root_id, prefix: prefix.to_string(), dirs, tracks })
    }

    pub fn stats(&self) -> Result<LibraryStats> {
        self.conn
            .query_row(
                "SELECT (SELECT count(*) FROM tracks WHERE missing = 0), (SELECT count(*) FROM albums WHERE track_count > 0),
                        (SELECT count(DISTINCT artist_id) FROM tracks WHERE missing = 0), (SELECT count(*) FROM tracks WHERE missing = 1),
                        (SELECT COALESCE(sum(duration_ms), 0) FROM tracks WHERE missing = 0), (SELECT count(*) FROM roots)",
                [],
                |r| Ok(LibraryStats { tracks: r.get(0)?, albums: r.get(1)?, artists: r.get(2)?, missing: r.get(3)?, duration_ms: r.get(4)?, roots: r.get(5)? }),
            )
            .map_err(e)
    }

    // ---------- user data ----------

    pub fn record_play(&self, id: i64) -> Result<()> {
        self.conn.execute("UPDATE tracks SET play_count = play_count + 1, last_played = ?2 WHERE id = ?1", params![id, crate::now_secs()]).map_err(e)?;
        Ok(())
    }

    pub fn set_rating(&self, id: i64, rating: Option<i64>) -> Result<()> {
        self.conn.execute("UPDATE tracks SET rating = ?2 WHERE id = ?1", params![id, rating.map(|r| r.clamp(0, 5))]).map_err(e)?;
        Ok(())
    }

    pub fn set_lyrics_offset(&self, id: i64, ms: i64) -> Result<()> {
        self.conn.execute("UPDATE tracks SET lyrics_offset_ms = ?2 WHERE id = ?1", params![id, ms.clamp(-600_000, 600_000)]).map_err(e)?;
        Ok(())
    }

    /// Stores ReplayGain values in the database only (never in your files).
    pub fn set_replaygain(&self, id: i64, info: &tekaudio_core::GainInfo, source: &str) -> Result<()> {
        self.conn
            .execute(
                "UPDATE tracks SET rg_track_gain=?2, rg_track_peak=?3, rg_album_gain=?4, rg_album_peak=?5, rg_source=?6 WHERE id = ?1",
                params![id, info.track_gain, info.track_peak, info.album_gain, info.album_peak, source],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn set_track_art(&self, track_id: i64, hash: &[u8], w: u32, h: u32, source: &str) -> Result<i64> {
        self.conn.execute("INSERT OR IGNORE INTO art(hash, width, height, source) VALUES (?1, ?2, ?3, ?4)", params![hash, w, h, source]).map_err(e)?;
        let art_id: i64 = self.conn.query_row("SELECT id FROM art WHERE hash = ?1", params![hash], |r| r.get(0)).map_err(e)?;
        self.conn.execute("UPDATE tracks SET art_id = ?2 WHERE id = ?1", params![track_id, art_id]).map_err(e)?;
        self.conn
            .execute("UPDATE albums SET art_id = COALESCE(art_id, ?2) WHERE id = (SELECT album_id FROM tracks WHERE id = ?1)", params![track_id, art_id])
            .map_err(e)?;
        Ok(art_id)
    }

    // ---------- settings (key/value) ----------

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional().map_err(e)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value]).map_err(e)?;
        Ok(())
    }

    // ---------- EQ presets (user) ----------

    pub fn save_eq_preset(&self, name: &str, preamp_db: f64, bands: &[f64; 10]) -> Result<()> {
        let json = serde_json::to_string(bands).map_err(e)?;
        self.conn
            .execute(
                "INSERT INTO eq_presets(name, preamp_db, bands_json) VALUES (?1, ?2, ?3) ON CONFLICT(name) DO UPDATE SET preamp_db = excluded.preamp_db, bands_json = excluded.bands_json",
                params![name, preamp_db, json],
            )
            .map_err(e)?;
        Ok(())
    }

    pub fn eq_presets(&self) -> Result<Vec<(String, f64, [f64; 10])>> {
        let mut st = self.conn.prepare("SELECT name, preamp_db, bands_json FROM eq_presets ORDER BY name").map_err(e)?;
        let v = st
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, String>(2)?)))
            .map_err(e)?
            .filter_map(|x| x.ok())
            .filter_map(|(n, p, j)| serde_json::from_str::<[f64; 10]>(&j).ok().map(|b| (n, p, b)))
            .collect();
        Ok(v)
    }

    pub fn delete_eq_preset(&self, name: &str) -> Result<()> {
        self.conn.execute("DELETE FROM eq_presets WHERE name = ?1", params![name]).map_err(e)?;
        Ok(())
    }

    // ---------- playlists ----------

    pub fn create_playlist(&self, name: &str) -> Result<i64> {
        let now = crate::now_secs();
        let name = if name.trim().is_empty() { "New playlist" } else { name.trim() };
        self.conn.execute("INSERT INTO playlists(name, created_at, updated_at) VALUES (?1, ?2, ?2)", params![name, now]).map_err(e)?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_playlist(&self, id: i64, name: &str) -> Result<()> {
        self.conn.execute("UPDATE playlists SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name.trim(), crate::now_secs()]).map_err(e)?;
        Ok(())
    }

    pub fn delete_playlist(&self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM playlists WHERE id = ?1", params![id]).map_err(e)?;
        Ok(())
    }

    pub fn playlists(&self) -> Result<Vec<PlaylistRow>> {
        let mut st = self
            .conn
            .prepare("SELECT p.id, p.name, (SELECT count(*) FROM playlist_items i WHERE i.playlist_id = p.id), p.updated_at FROM playlists p ORDER BY p.name COLLATE NOCASE, p.id")
            .map_err(e)?;
        let v = st
            .query_map([], |r| Ok(PlaylistRow { id: r.get(0)?, name: r.get(1)?, count: r.get(2)?, updated_at: r.get(3)? }))
            .map_err(e)?
            .filter_map(|x| x.ok())
            .collect();
        Ok(v)
    }

    pub fn playlist_items(&self, id: i64) -> Result<Vec<PlaylistItem>> {
        let rows: Vec<(i64, Option<i64>, Option<String>)> = {
            let mut st = self.conn.prepare("SELECT pos, track_id, raw_path FROM playlist_items WHERE playlist_id = ?1 ORDER BY pos").map_err(e)?;
            let v = st.query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(e)?.filter_map(|x| x.ok()).collect();
            v
        };
        let mut out = Vec::with_capacity(rows.len());
        for (pos, tid, raw) in rows {
            let track = match tid {
                Some(t) => self.track(t)?,
                None => None,
            };
            out.push(PlaylistItem { pos, track, raw_path: raw });
        }
        Ok(out)
    }

    /// Replaces a playlist's items: each is a library track, or a path we could not match
    /// (kept, so nothing is lost when a drive is unplugged).
    pub fn set_playlist_items(&self, id: i64, items: &[(Option<i64>, Option<String>)]) -> Result<()> {
        let tx = self.conn.unchecked_transaction().map_err(e)?;
        tx.execute("DELETE FROM playlist_items WHERE playlist_id = ?1", params![id]).map_err(e)?;
        for (pos, (tid, raw)) in items.iter().enumerate() {
            tx.execute("INSERT INTO playlist_items(playlist_id, pos, track_id, raw_path) VALUES (?1, ?2, ?3, ?4)", params![id, pos as i64, tid, raw]).map_err(e)?;
        }
        tx.execute("UPDATE playlists SET updated_at = ?2 WHERE id = ?1", params![id, crate::now_secs()]).map_err(e)?;
        tx.commit().map_err(e)
    }

    pub fn add_to_playlist(&self, id: i64, track_ids: &[i64]) -> Result<()> {
        let mut items: Vec<(Option<i64>, Option<String>)> = self.playlist_items(id)?.into_iter().map(|i| (i.track.map(|t| t.id), i.raw_path)).collect();
        items.extend(track_ids.iter().map(|t| (Some(*t), None)));
        self.set_playlist_items(id, &items)
    }

    pub fn set_playlist_m3u8_path(&self, id: i64, path: &str) -> Result<()> {
        self.conn.execute("UPDATE playlists SET m3u8_path = ?2 WHERE id = ?1", params![id, path]).map_err(e)?;
        Ok(())
    }

    // ---------- queue (save / restore) ----------

    pub fn save_queue(&self, q: &crate::queue::Queue, position_ms: u64) -> Result<()> {
        let tx = self.conn.unchecked_transaction().map_err(e)?;
        tx.execute("DELETE FROM queue", []).map_err(e)?;
        for (pos, it) in q.items().iter().enumerate() {
            tx.execute("INSERT INTO queue(pos, track_id) VALUES (?1, ?2)", params![pos as i64, it.track_id]).map_err(e)?;
        }
        let state = serde_json::to_string(&crate::queue::SavedQueue::from_queue(q, position_ms)).map_err(e)?;
        tx.execute("INSERT INTO settings(key, value) VALUES ('queue.state', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![state]).map_err(e)?;
        tx.commit().map_err(e)
    }

    pub fn load_queue(&self) -> Result<Option<(crate::queue::Queue, u64)>> {
        let Some(s) = self.get_setting("queue.state")? else { return Ok(None) };
        let saved: crate::queue::SavedQueue = serde_json::from_str(&s).map_err(e)?;
        Ok(Some(saved.into_queue()))
    }
}
