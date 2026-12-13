//! TekMusic desktop shell: the bridge between the glass window and tekmusic-core.
//! Every Tauri command is a thin wrapper round an AppState method, so the whole bridge is tested
//! without a window (see tests.rs). The only door to the outside is open_external_url, which
//! accepts nothing but TekMusic's GitHub page and overseer.ae.
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tekmusic_core::art::ArtCache;
use tekmusic_core::audio::loudness::resolve_gain_db;
use tekmusic_core::audio::{EqSettings, Player, PlayerEvent, PlayerStatus, Source, EQ_PRESETS};
use tekmusic_core::db::{AlbumRow, AlbumSort, ArtistRow, FolderListing, Library, LibraryStats, PlaylistItem, PlaylistRow, RootRow, TrackRow, TrackSort};
use tekmusic_core::diagnose::Report;
use tekmusic_core::lrc::Lyrics;
use tekmusic_core::paths::{strip_windows_verbatim, DataPaths};
use tekmusic_core::queue::{Queue, QueueItem, Repeat};
use tekmusic_core::rgscan::{self, RgResult};
use tekmusic_core::scanner::{self, ScanReport};
use tekmusic_core::settings::Settings;
use tekmusic_core::tags::{self, TagData, TagEdit};

pub mod media;

pub type CmdResult<T> = Result<T, String>;

pub const TAURI_CONF: &str = include_str!("../tauri.conf.json");
pub const CAPABILITIES: &str = include_str!("../capabilities/default.json");
pub const LINKED_CRATES: &str = include_str!(concat!(env!("OUT_DIR"), "/linked-crates.txt"));
pub const LINKS: [&str; 2] = [tekmusic_core::GITHUB_URL, tekmusic_core::OVERSEER_URL];

pub fn linked_crates() -> Vec<String> {
    LINKED_CRATES.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

/// The headless self-test behind "TekMusic --diagnose".
pub fn diagnose() -> Report {
    let names = linked_crates();
    tekmusic_core::diagnose::run_diagnostics(&tekmusic_core::diagnose::Context { linked_crates: Some(&names), exe_name: "TekMusic.exe" })
}

/// Frameless, offline window; no network, shell, file-system or opener permission.
pub fn check_window_config(conf: &str, caps: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(conf).map_err(|e| format!("tauri.conf.json: {e}"))?;
    let w = &v["app"]["windows"][0];
    if w["decorations"] != serde_json::json!(false) || w["shadow"] != serde_json::json!(false) {
        return Err("the window must be frameless (decorations and shadow off)".into());
    }
    if v["productName"] != serde_json::json!("TekMusic") || v["mainBinaryName"] != serde_json::json!("TekMusic") || v["version"].as_str() != Some(tekmusic_core::VERSION) {
        return Err("product name, binary name or version does not match".into());
    }
    let csp = v["app"]["security"]["csp"].as_str().unwrap_or("");
    if csp.is_empty() || csp.contains("https:") || csp.contains("http://*") || csp.contains("ws:") {
        return Err(format!("content policy allows the network: {csp}"));
    }
    let c: serde_json::Value = serde_json::from_str(caps).map_err(|e| format!("capabilities: {e}"))?;
    let perms = c["permissions"].to_string();
    for bad in ["opener", "http", "shell", "fs:", "clipboard", "updater", "websocket"] {
        if perms.contains(bad) {
            return Err(format!("window permission \"{bad}\" is not allowed"));
        }
    }
    Ok("frameless glass window; no network, shell, file or opener permission".into())
}

/// Open TekMusic's GitHub page or overseer.ae. Nothing else passes.
pub fn check_link(url: &str) -> CmdResult<&'static str> {
    LINKS.iter().find(|l| **l == url).copied().ok_or_else(|| "TekMusic only opens its own GitHub page and overseer.ae.".to_string())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// What a tray item, a media key or the mini-player asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Action {
    PlayPause,
    Next,
    Previous,
    Stop,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    pub data_dir: String,
    pub portable: bool,
    pub github: String,
    pub overseer: String,
    pub sqlite: String,
    pub audio_backend: String,
    pub media_keys: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowState {
    pub status: PlayerStatus,
    pub entry: Option<u64>,
    pub track: Option<TrackRow>,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: f32,
    pub muted: bool,
    pub queue_len: usize,
    pub scanning: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub entry: u64,
    pub track: Option<TrackRow>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueView {
    pub items: Vec<QueueEntry>,
    pub cursor: Option<usize>,
    pub shuffle: bool,
    pub repeat: Repeat,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLyrics {
    pub lyrics: Option<Lyrics>,
    pub offset_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TagView {
    pub track_id: i64,
    pub path: String,
    pub tags: TagData,
    pub backup_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EqPreset {
    pub name: String,
    pub builtin: bool,
    pub preamp_db: f64,
    pub bands_db: [f64; 10],
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RgSummary {
    pub measured: usize,
    pub failed: usize,
    pub results: Vec<RgResult>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub busy: bool,
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UiEvent {
    TrackChanged { entry: u64, track_id: i64 },
    QueueEnded,
    PlayError { message: String },
    Library,
    Toast { ok: bool, text: String },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnoseSummary {
    pub ok: bool,
    pub passed: usize,
    pub total: usize,
    pub text: String,
}

pub struct AppState {
    pub paths: DataPaths,
    lib: Mutex<Library>,
    settings: Mutex<Settings>,
    queue: Mutex<Queue>,
    player: Player,
    art: ArtCache,
    /// Engine token of the source already handed over for the gapless join.
    preloaded: Mutex<Option<u64>>,
    /// Engine token -> queue entry, for the sources of the current load. Every source gets a fresh
    /// token, so repeat-one (the same entry twice in a row) still reports each start, and events
    /// from before a new load are recognised as stale and ignored.
    tokens: Mutex<HashMap<u64, u64>>,
    next_token: AtomicU64,
    scanning: Arc<AtomicBool>,
    rg_busy: AtomicBool,
    rg_done: AtomicUsize,
    rg_total: AtomicUsize,
    rg_last: Mutex<Vec<RgResult>>,
    last_save: Mutex<Instant>,
    media_note: Mutex<String>,
}

impl AppState {
    /// prefer_null: render to the silent real-time output (tests, headless machines).
    pub fn new(paths: DataPaths, prefer_null: bool) -> CmdResult<AppState> {
        paths.ensure().map_err(|e| format!("Could not create {}: {e}", paths.root.display()))?;
        let lib = Library::open(&paths.db)?;
        let settings = Settings::load(&paths.settings);
        let player = Player::new(settings.eq.clone(), prefer_null);
        player.set_volume(if settings.muted { 0.0 } else { settings.volume });
        let mut queue = Queue::new();
        let mut resume_ms = 0;
        if settings.resume_on_start {
            if let Ok(Some((q, pos))) = lib.load_queue() {
                queue = q;
                resume_ms = pos;
            }
        }
        let st = AppState {
            art: ArtCache::new(paths.art_cache.clone()),
            paths,
            lib: Mutex::new(lib),
            settings: Mutex::new(settings),
            queue: Mutex::new(queue),
            player,
            preloaded: Mutex::new(None),
            tokens: Mutex::new(HashMap::new()),
            next_token: AtomicU64::new(1),
            scanning: Arc::new(AtomicBool::new(false)),
            rg_busy: AtomicBool::new(false),
            rg_done: AtomicUsize::new(0),
            rg_total: AtomicUsize::new(0),
            rg_last: Mutex::new(Vec::new()),
            last_save: Mutex::new(Instant::now()),
            media_note: Mutex::new("not started".into()),
        };
        if lock(&st.queue).current().is_some() {
            st.start_current(false, resume_ms);
        }
        Ok(st)
    }

    pub fn app_info(&self) -> AppInfo {
        let lib = lock(&self.lib);
        let s = self.player.status();
        AppInfo {
            version: tekmusic_core::VERSION.into(),
            data_dir: self.paths.root.display().to_string(),
            portable: self.paths.portable,
            github: tekmusic_core::GITHUB_URL.into(),
            overseer: tekmusic_core::OVERSEER_URL.into(),
            sqlite: lib.sqlite_version(),
            audio_backend: format!("{} - {}", s.backend, s.device),
            media_keys: lock(&self.media_note).clone(),
        }
    }

    pub fn set_media_note(&self, s: String) {
        *lock(&self.media_note) = s;
    }

    // ---- settings ----

    pub fn get_settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn save_settings(&self, s: Settings) -> CmdResult<Settings> {
        let s = s.normalized();
        s.save(&self.paths.settings)?;
        let old = std::mem::replace(&mut *lock(&self.settings), s.clone());
        if old.eq != s.eq {
            self.player.set_eq(s.eq.clone());
        }
        self.player.set_volume(if s.muted { 0.0 } else { s.volume });
        if old.replay_gain != s.replay_gain {
            self.refresh_preload();
        }
        Ok(s)
    }

    pub fn close_to_tray(&self) -> bool {
        lock(&self.settings).close_to_tray
    }

    // ---- library ----

    pub fn stats(&self) -> CmdResult<LibraryStats> {
        lock(&self.lib).stats()
    }
    pub fn roots(&self) -> CmdResult<Vec<RootRow>> {
        lock(&self.lib).roots()
    }
    pub fn add_root(&self, path: &str) -> CmdResult<i64> {
        let p = std::fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?;
        // Windows canonicalize returns `\\?\C:\...`; store and show the plain `C:\...` form.
        let p = strip_windows_verbatim(&p);
        if !p.is_dir() {
            return Err(format!("{path} is not a folder"));
        }
        lock(&self.lib).add_root(&p)
    }
    pub fn remove_root(&self, id: i64) -> CmdResult<()> {
        lock(&self.lib).remove_root(id)
    }

    /// Scans every library folder on its own database connection, so browsing stays quick.
    /// Album art is collected afterwards. Returns one report per folder.
    pub fn scan_blocking(&self) -> CmdResult<Vec<ScanReport>> {
        if self.scanning.swap(true, Ordering::SeqCst) {
            return Err("A scan is already running.".into());
        }
        let r = (|| {
            let lib = Library::open(&self.paths.db)?;
            let reports: Vec<ScanReport> = scanner::scan_all(&lib, |_| {}).into_iter().collect::<Result<_, _>>()?;
            self.collect_art(&lib);
            Ok(reports)
        })();
        self.scanning.store(false, Ordering::SeqCst);
        r
    }

    fn collect_art(&self, lib: &Library) {
        let mut offset = 0;
        loop {
            let Ok(albums) = lib.list_albums(AlbumSort::Title, offset, 500) else { return };
            if albums.is_empty() {
                return;
            }
            offset += albums.len();
            for a in albums.iter().filter(|a| a.art.is_none()) {
                if let Ok(ts) = lib.album_tracks(a.id) {
                    for t in ts.iter().take(3) {
                        if let Ok(Some(_)) = self.art.ensure_for_track(lib, t.id) {
                            break;
                        }
                    }
                }
            }
        }
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    pub fn search(&self, q: &str, limit: usize) -> CmdResult<Vec<TrackRow>> {
        lock(&self.lib).search(q, limit.clamp(1, 1000))
    }
    pub fn count_tracks(&self) -> CmdResult<i64> {
        lock(&self.lib).count_tracks()
    }
    pub fn list_tracks(&self, sort: TrackSort, desc: bool, offset: usize, limit: usize) -> CmdResult<Vec<TrackRow>> {
        lock(&self.lib).list_tracks(sort, desc, offset, limit.clamp(1, 2000))
    }
    pub fn all_track_ids(&self, sort: TrackSort) -> CmdResult<Vec<i64>> {
        lock(&self.lib).all_track_ids(sort)
    }
    pub fn list_albums(&self, sort: AlbumSort, offset: usize, limit: usize) -> CmdResult<Vec<AlbumRow>> {
        lock(&self.lib).list_albums(sort, offset, limit.clamp(1, 2000))
    }
    pub fn album_tracks(&self, id: i64) -> CmdResult<Vec<TrackRow>> {
        lock(&self.lib).album_tracks(id)
    }
    pub fn list_artists(&self, offset: usize, limit: usize) -> CmdResult<Vec<ArtistRow>> {
        lock(&self.lib).list_artists(offset, limit.clamp(1, 5000))
    }
    pub fn artist_tracks(&self, id: i64) -> CmdResult<Vec<TrackRow>> {
        lock(&self.lib).artist_tracks(id)
    }
    pub fn list_folder(&self, root_id: i64, prefix: &str) -> CmdResult<FolderListing> {
        lock(&self.lib).list_folder(root_id, prefix)
    }
    pub fn track(&self, id: i64) -> CmdResult<Option<TrackRow>> {
        lock(&self.lib).track(id)
    }
    pub fn set_rating(&self, id: i64, rating: Option<i64>) -> CmdResult<()> {
        lock(&self.lib).set_rating(id, rating.map(|r| r.clamp(0, 5)))
    }

    /// Album art as WebP bytes for the tekart: address (hash/size).
    pub fn art_bytes(&self, path: &str) -> CmdResult<(Vec<u8>, &'static str)> {
        let mut parts = path.trim_matches('/').split('/');
        let hash = parts.next().unwrap_or("");
        let size = parts.next().and_then(|s| s.parse().ok()).unwrap_or(256);
        self.art.thumbnail(hash, size)
    }

    // ---- playback ----

    fn source_for(&self, lib: &Library, q: &Queue, item: QueueItem, start_ms: u64) -> Option<Source> {
        let t = lib.track(item.track_id).ok()??;
        let s = lock(&self.settings);
        // "Album" context when the queue holds other tracks of the same album (Auto mode).
        let album_ctx = t.album_id.is_some() && q.items().iter().filter(|i| i.entry != item.entry).filter_map(|i| lib.track(i.track_id).ok().flatten()).any(|o| o.album_id == t.album_id);
        let token = self.next_token.fetch_add(1, Ordering::SeqCst);
        lock(&self.tokens).insert(token, item.entry);
        let mut src = Source::new(t.file(), token);
        src.gain_db = resolve_gain_db(&s.replay_gain, &t.gain_info(), album_ctx);
        src.start_frame = start_ms * t.sample_rate.unwrap_or(44_100).max(1) as u64 / 1000;
        Some(src)
    }

    /// Loads the queue's current track (and the next one, for the gapless join).
    fn start_current(&self, play: bool, start_ms: u64) {
        let lib = lock(&self.lib);
        let q = lock(&self.queue);
        lock(&self.tokens).clear();
        let Some(cur) = q.current() else {
            self.player.stop();
            return;
        };
        let mut sources: Vec<Source> = self.source_for(&lib, &q, cur, start_ms).into_iter().collect();
        let next = q.peek_auto_next();
        let mut pre = lock(&self.preloaded);
        *pre = None;
        if let Some(n) = next {
            if let Some(s) = self.source_for(&lib, &q, n, 0) {
                *pre = Some(s.token);
                sources.push(s);
            }
        }
        self.player.load(sources, play);
    }

    /// The queue changed after the current track: hand the engine the new "next".
    fn refresh_preload(&self) {
        let lib = lock(&self.lib);
        let q = lock(&self.queue);
        self.player.clear_upcoming();
        let mut pre = lock(&self.preloaded);
        if let Some(old) = pre.take() {
            lock(&self.tokens).remove(&old);
        }
        if q.current().is_some() {
            if let Some(n) = q.peek_auto_next() {
                if let Some(s) = self.source_for(&lib, &q, n, 0) {
                    *pre = Some(s.token);
                    self.player.append(vec![s]);
                }
            }
        }
    }

    pub fn play_tracks(&self, ids: &[i64], start: usize) -> CmdResult<()> {
        if ids.is_empty() {
            return Err("Nothing to play.".into());
        }
        lock(&self.queue).set_tracks(ids, start.min(ids.len() - 1));
        self.start_current(true, 0);
        self.save_queue();
        Ok(())
    }

    pub fn enqueue(&self, ids: &[i64], next: bool) -> CmdResult<()> {
        let was_empty = {
            let mut q = lock(&self.queue);
            let empty = q.current().is_none();
            if next { q.insert_next(ids) } else { q.append(ids) }
            if empty && !q.is_empty() {
                let first = q.items()[0].entry;
                q.jump_to(first);
            }
            empty
        };
        if was_empty {
            self.start_current(false, 0);
        } else {
            self.refresh_preload();
        }
        self.save_queue();
        Ok(())
    }

    pub fn queue_view(&self) -> CmdResult<QueueView> {
        let q = lock(&self.queue).clone();
        let order = q.play_order();
        let ids: Vec<i64> = order.iter().map(|i| i.track_id).collect();
        let rows = lock(&self.lib).tracks_by_ids(&ids)?;
        let by_id: std::collections::HashMap<i64, TrackRow> = rows.into_iter().map(|t| (t.id, t)).collect();
        Ok(QueueView { items: order.iter().map(|i| QueueEntry { entry: i.entry, track: by_id.get(&i.track_id).cloned() }).collect(), cursor: q.cursor_pos(), shuffle: q.shuffle(), repeat: q.repeat() })
    }

    pub fn queue_jump(&self, entry: u64) -> CmdResult<()> {
        lock(&self.queue).jump_to(entry).ok_or("That queue entry is gone.")?;
        self.start_current(true, 0);
        Ok(())
    }

    pub fn queue_remove(&self, entry: u64) -> CmdResult<()> {
        let was_current = lock(&self.queue).current().map(|c| c.entry) == Some(entry);
        lock(&self.queue).remove(entry);
        if was_current {
            let playing = self.player.status().playing;
            self.start_current(playing, 0);
        } else {
            self.refresh_preload();
        }
        self.save_queue();
        Ok(())
    }

    pub fn queue_move(&self, entry: u64, to: usize) -> CmdResult<()> {
        lock(&self.queue).move_entry(entry, to);
        self.refresh_preload();
        self.save_queue();
        Ok(())
    }

    pub fn queue_clear(&self) -> CmdResult<()> {
        lock(&self.queue).clear();
        *lock(&self.preloaded) = None;
        self.player.stop();
        self.save_queue();
        Ok(())
    }

    pub fn set_shuffle(&self, on: bool) -> CmdResult<()> {
        {
            let mut q = lock(&self.queue);
            q.set_seed(tekmusic_core::now_secs() as u64 ^ 0x7e6d_7573_6963);
            q.set_shuffle(on);
        }
        self.refresh_preload();
        self.save_queue();
        Ok(())
    }

    pub fn set_repeat(&self, r: Repeat) -> CmdResult<()> {
        lock(&self.queue).set_repeat(r);
        self.refresh_preload();
        self.save_queue();
        Ok(())
    }

    pub fn act(&self, a: Action) -> CmdResult<String> {
        match a {
            Action::PlayPause => {
                if lock(&self.queue).current().is_none() {
                    return Err("The queue is empty.".into());
                }
                let st = self.player.status();
                if st.token.is_none() {
                    self.start_current(true, 0);
                } else {
                    self.player.toggle();
                }
                Ok(if st.playing { "Paused" } else { "Playing" }.into())
            }
            Action::Next => {
                let n = lock(&self.queue).next();
                if n.is_none() {
                    return Err("End of the queue.".into());
                }
                self.start_current(true, 0);
                Ok("Next track".into())
            }
            Action::Previous => {
                if self.player.status().position_ms > 3000 {
                    self.player.seek_ms(0);
                } else {
                    lock(&self.queue).prev();
                    self.start_current(true, 0);
                }
                Ok("Previous track".into())
            }
            Action::Stop => {
                self.player.pause();
                self.player.seek_ms(0);
                Ok("Stopped".into())
            }
        }
    }

    pub fn seek(&self, ms: u64) {
        self.player.seek_ms(ms);
    }

    pub fn set_volume(&self, v: f32, muted: bool) -> CmdResult<()> {
        let mut s = lock(&self.settings);
        s.volume = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.8 };
        s.muted = muted;
        self.player.set_volume(if muted { 0.0 } else { s.volume });
        s.save(&self.paths.settings)
    }

    pub fn now(&self) -> NowState {
        let status = self.player.status();
        let q = lock(&self.queue);
        let entry = status.token.and_then(|t| lock(&self.tokens).get(&t).copied()).or(q.current().map(|c| c.entry));
        let track_id = entry.and_then(|e| q.items().iter().find(|i| i.entry == e).map(|i| i.track_id));
        let track = track_id.and_then(|id| lock(&self.lib).track(id).ok().flatten());
        let s = lock(&self.settings);
        NowState { status, entry, track, shuffle: q.shuffle(), repeat: q.repeat(), volume: s.volume, muted: s.muted, queue_len: q.len(), scanning: self.is_scanning() }
    }

    /// Engine events -> queue position, play counts, the next gapless preload, UI events.
    pub fn pump(&self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        for ev in self.player.poll_events() {
            match ev {
                PlayerEvent::TrackStarted { token } => {
                    // Not from the current load: a stale event from before a jump. Ignore it.
                    let Some(entry) = lock(&self.tokens).get(&token).copied() else { continue };
                    let item = {
                        let mut q = lock(&self.queue);
                        let pre = *lock(&self.preloaded);
                        if pre == Some(token) && q.peek_auto_next().map(|n| n.entry) == Some(entry) {
                            q.advance_auto();
                        } else if q.current().map(|c| c.entry) != Some(entry) {
                            q.jump_to(entry);
                        }
                        q.current()
                    };
                    if let Some(it) = item.filter(|i| i.entry == entry) {
                        let _ = lock(&self.lib).record_play(it.track_id);
                        out.push(UiEvent::TrackChanged { entry, track_id: it.track_id });
                    }
                    self.refresh_preload();
                    self.save_queue();
                }
                PlayerEvent::QueueEnded => out.push(UiEvent::QueueEnded),
                PlayerEvent::Error { path, message, .. } => out.push(UiEvent::PlayError { message: format!("Could not play {path}: {message}") }),
                PlayerEvent::DeviceChanged { device } => out.push(UiEvent::Toast { ok: true, text: format!("Now playing through {device}") }),
            }
        }
        let due = lock(&self.last_save).elapsed() > Duration::from_secs(5);
        if due && self.player.status().playing {
            self.save_queue();
        }
        out
    }

    pub fn save_queue(&self) {
        *lock(&self.last_save) = Instant::now();
        let pos = self.player.status().position_ms;
        let q = lock(&self.queue).clone();
        let _ = lock(&self.lib).save_queue(&q, pos);
    }

    // ---- sound ----

    pub fn set_eq(&self, eq: EqSettings) -> CmdResult<EqSettings> {
        let eq = eq.normalized();
        self.player.set_eq(eq.clone());
        let mut s = lock(&self.settings);
        s.eq = eq.clone();
        s.save(&self.paths.settings)?;
        Ok(eq)
    }

    pub fn eq_presets(&self) -> CmdResult<Vec<EqPreset>> {
        let mut v: Vec<EqPreset> = EQ_PRESETS.iter().map(|(n, b)| EqPreset { name: n.to_string(), builtin: true, preamp_db: 0.0, bands_db: *b }).collect();
        for (name, pre, bands) in lock(&self.lib).eq_presets()? {
            v.push(EqPreset { name, builtin: false, preamp_db: pre, bands_db: bands });
        }
        Ok(v)
    }

    pub fn save_eq_preset(&self, name: &str, preamp_db: f64, bands: [f64; 10]) -> CmdResult<()> {
        let name = name.trim();
        if name.is_empty() || EQ_PRESETS.iter().any(|p| p.0.eq_ignore_ascii_case(name)) {
            return Err("Pick a new name (built-in preset names are taken).".into());
        }
        lock(&self.lib).save_eq_preset(name, preamp_db.clamp(-12.0, 12.0), &bands.map(|b| b.clamp(-12.0, 12.0)))
    }

    pub fn delete_eq_preset(&self, name: &str) -> CmdResult<()> {
        lock(&self.lib).delete_eq_preset(name)
    }

    // ---- lyrics ----

    pub fn lyrics(&self, track_id: i64) -> CmdResult<TrackLyrics> {
        let t = self.track(track_id)?.ok_or("Track not found.")?;
        let embedded = tags::read_tags(&t.file()).ok().and_then(|d| d.lyrics);
        Ok(TrackLyrics { lyrics: tekmusic_core::lrc::load_for_track(&t.file(), embedded.as_deref()), offset_ms: t.lyrics_offset_ms })
    }

    pub fn set_lyrics_offset(&self, track_id: i64, ms: i64) -> CmdResult<()> {
        lock(&self.lib).set_lyrics_offset(track_id, ms)
    }

    // ---- tags (explicit Save only) ----

    pub fn read_tags(&self, track_id: i64) -> CmdResult<TagView> {
        let t = self.track(track_id)?.ok_or("Track not found.")?;
        Ok(TagView { track_id, path: t.path.clone(), tags: tags::read_tags(&t.file())?, backup_default: lock(&self.settings).backup_before_write })
    }

    /// Writes the edit into the file (safely), then refreshes that one track in the library.
    pub fn write_tags(&self, track_id: i64, edit: &TagEdit, backup: bool) -> CmdResult<TrackRow> {
        let t = self.track(track_id)?.ok_or("Track not found.")?;
        tags::write_tags(&t.file(), edit, backup)?;
        let lib = lock(&self.lib);
        let root = lib.roots()?.into_iter().find(|r| r.id == t.root_id).ok_or("library folder not found")?;
        let rec = scanner::record_for(t.root_id, Path::new(&root.path), &t.file())?;
        lib.write_batch(|l| l.upsert_track(&rec))?;
        lib.refresh_aggregates()?;
        lib.track(track_id)?.ok_or_else(|| "Track vanished after saving.".into())
    }

    // ---- ReplayGain (database first; files only on the explicit button) ----

    pub fn rg_scan(&self, ids: Option<Vec<i64>>) -> CmdResult<RgSummary> {
        if self.rg_busy.swap(true, Ordering::SeqCst) {
            return Err("A loudness scan is already running.".into());
        }
        let r = (|| {
            let ids = match ids {
                Some(v) => v,
                None => self.all_track_ids(TrackSort::Album)?,
            };
            let jobs = rgscan::jobs_for_tracks(&lock(&self.lib), &ids)?;
            self.rg_total.store(jobs.len(), Ordering::SeqCst);
            self.rg_done.store(0, Ordering::SeqCst);
            let res = rgscan::measure(&jobs, |d, _| self.rg_done.store(d, Ordering::Relaxed));
            rgscan::save_to_library(&lock(&self.lib), &res)?;
            let failed = res.iter().filter(|r| r.error.is_some()).count();
            *lock(&self.rg_last) = res.clone();
            Ok(RgSummary { measured: res.len() - failed, failed, results: res })
        })();
        self.rg_busy.store(false, Ordering::SeqCst);
        if r.is_ok() {
            self.refresh_preload();
        }
        r
    }

    pub fn rg_progress(&self) -> Progress {
        Progress { busy: self.rg_busy.load(Ordering::SeqCst), done: self.rg_done.load(Ordering::Relaxed), total: self.rg_total.load(Ordering::Relaxed) }
    }

    /// The explicit "Write tags to files" button, for the last scan's results.
    pub fn rg_write_tags(&self, backup: bool) -> CmdResult<(usize, Vec<String>)> {
        let res = lock(&self.rg_last).clone();
        if res.is_empty() {
            return Err("Run a loudness scan first.".into());
        }
        Ok(rgscan::write_to_files(&res, backup))
    }

    // ---- playlists ----

    pub fn playlists(&self) -> CmdResult<Vec<PlaylistRow>> {
        lock(&self.lib).playlists()
    }
    pub fn playlist_items(&self, id: i64) -> CmdResult<Vec<PlaylistItem>> {
        lock(&self.lib).playlist_items(id)
    }
    pub fn create_playlist(&self, name: &str, track_ids: &[i64]) -> CmdResult<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the playlist a name.".into());
        }
        let lib = lock(&self.lib);
        let id = lib.create_playlist(name)?;
        if !track_ids.is_empty() {
            lib.add_to_playlist(id, track_ids)?;
        }
        Ok(id)
    }
    pub fn rename_playlist(&self, id: i64, name: &str) -> CmdResult<()> {
        lock(&self.lib).rename_playlist(id, name.trim())
    }
    pub fn delete_playlist(&self, id: i64) -> CmdResult<()> {
        lock(&self.lib).delete_playlist(id)
    }
    pub fn add_to_playlist(&self, id: i64, track_ids: &[i64]) -> CmdResult<()> {
        lock(&self.lib).add_to_playlist(id, track_ids)
    }
    /// Reorder or remove: the new list of positions (indexes into the current items).
    pub fn reorder_playlist(&self, id: i64, order: &[usize]) -> CmdResult<()> {
        let lib = lock(&self.lib);
        let items = lib.playlist_items(id)?;
        let new: Vec<(Option<i64>, Option<String>)> = order.iter().filter_map(|&i| items.get(i)).map(|it| (it.track.as_ref().map(|t| t.id), it.raw_path.clone())).collect();
        lib.set_playlist_items(id, &new)
    }

    /// Imports a .m3u8/.m3u file as a new playlist. Entries not in the library are kept as paths.
    pub fn import_m3u8(&self, path: &str) -> CmdResult<(i64, usize, usize)> {
        let p = PathBuf::from(path);
        let bytes = std::fs::read(&p).map_err(|e| format!("{path}: {e}"))?;
        let text = String::from_utf8_lossy(&bytes);
        let raw_base = p.parent().unwrap_or(Path::new("."));
        let base = std::fs::canonicalize(raw_base)
            .map(|c| tekmusic_core::paths::strip_windows_verbatim(&c))
            .unwrap_or_else(|_| raw_base.to_path_buf());
        let entries = tekmusic_core::m3u::parse(&text, &base);
        let lib = lock(&self.lib);
        let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "Imported".into());
        let id = lib.create_playlist(&name)?;
        let mut items = Vec::new();
        let mut found = 0;
        for e in &entries {
            let t = lib.find_track_by_path(&e.path)?;
            found += t.is_some() as usize;
            items.push((t.map(|t| t.id), Some(e.raw.clone())));
        }
        lib.set_playlist_items(id, &items)?;
        lib.set_playlist_m3u8_path(id, path)?;
        Ok((id, found, entries.len()))
    }

    /// Writes a playlist as UTF-8 .m3u8 with paths relative to where the file is saved.
    pub fn export_m3u8(&self, id: i64, path: &str) -> CmdResult<usize> {
        let p = PathBuf::from(path);
        let raw_base = p.parent().unwrap_or(Path::new(".")).to_path_buf();
        let base = std::fs::canonicalize(&raw_base)
            .map(|c| tekmusic_core::paths::strip_windows_verbatim(&c))
            .unwrap_or(raw_base);
        let items = lock(&self.lib).playlist_items(id)?;
        let tracks: Vec<TrackRow> = items.into_iter().filter_map(|i| i.track).collect();
        let files: Vec<PathBuf> = tracks.iter().map(|t| t.file()).collect();
        let w: Vec<tekmusic_core::m3u::WriteItem> =
            tracks.iter().zip(&files).map(|(t, f)| tekmusic_core::m3u::WriteItem { path: f, duration_ms: Some(t.duration_ms), artist: Some(&t.artist), title: Some(&t.title) }).collect();
        let text = tekmusic_core::m3u::write(&w, &base, true);
        let tmp = p.with_extension("m3u8.tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{path}: {e}"))?;
        std::fs::rename(&tmp, &p).map_err(|e| format!("{path}: {e}"))?;
        lock(&self.lib).set_playlist_m3u8_path(id, path)?;
        Ok(w.len())
    }

    pub fn shutdown(&self) {
        self.save_queue();
        self.player.pause();
    }
}

// ---- Tauri commands (thin wrappers; slow work off the window thread) ----

async fn blocking<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&AppState) -> CmdResult<T> + Send + 'static) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<AppState>())).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_app_info(st: State<AppState>) -> AppInfo {
    st.app_info()
}
#[tauri::command]
fn get_settings(st: State<AppState>) -> Settings {
    st.get_settings()
}
#[tauri::command]
fn save_settings(app: AppHandle, st: State<AppState>, settings: Settings) -> CmdResult<Settings> {
    let s = st.save_settings(settings)?;
    if let Some(m) = app.get_webview_window("mini") {
        let _ = m.set_always_on_top(s.mini_on_top);
    }
    let _ = app.emit("tekmusic://settings", &s);
    Ok(s)
}
#[tauri::command]
fn library_stats(st: State<AppState>) -> CmdResult<LibraryStats> {
    st.stats()
}
#[tauri::command]
fn list_roots(st: State<AppState>) -> CmdResult<Vec<RootRow>> {
    st.roots()
}
#[tauri::command]
async fn add_root(app: AppHandle, path: String) -> CmdResult<i64> {
    let id = blocking(app.clone(), move |st| st.add_root(&path)).await?;
    spawn_scan(&app);
    Ok(id)
}
#[tauri::command]
fn remove_root(app: AppHandle, st: State<AppState>, id: i64) -> CmdResult<()> {
    st.remove_root(id)?;
    let _ = app.emit("tekmusic://event", UiEvent::Library);
    Ok(())
}
#[tauri::command]
fn rescan(app: AppHandle) {
    spawn_scan(&app);
}
#[tauri::command]
async fn search(app: AppHandle, query: String, limit: usize) -> CmdResult<Vec<TrackRow>> {
    blocking(app, move |st| st.search(&query, limit)).await
}
#[tauri::command]
fn count_tracks(st: State<AppState>) -> CmdResult<i64> {
    st.count_tracks()
}
#[tauri::command]
async fn list_tracks(app: AppHandle, sort: TrackSort, desc: bool, offset: usize, limit: usize) -> CmdResult<Vec<TrackRow>> {
    blocking(app, move |st| st.list_tracks(sort, desc, offset, limit)).await
}
#[tauri::command]
async fn all_track_ids(app: AppHandle, sort: TrackSort) -> CmdResult<Vec<i64>> {
    blocking(app, move |st| st.all_track_ids(sort)).await
}
#[tauri::command]
async fn list_albums(app: AppHandle, sort: AlbumSort, offset: usize, limit: usize) -> CmdResult<Vec<AlbumRow>> {
    blocking(app, move |st| st.list_albums(sort, offset, limit)).await
}
#[tauri::command]
async fn album_tracks(app: AppHandle, id: i64) -> CmdResult<Vec<TrackRow>> {
    blocking(app, move |st| st.album_tracks(id)).await
}
#[tauri::command]
async fn list_artists(app: AppHandle, offset: usize, limit: usize) -> CmdResult<Vec<ArtistRow>> {
    blocking(app, move |st| st.list_artists(offset, limit)).await
}
#[tauri::command]
async fn artist_tracks(app: AppHandle, id: i64) -> CmdResult<Vec<TrackRow>> {
    blocking(app, move |st| st.artist_tracks(id)).await
}
#[tauri::command]
async fn list_folder(app: AppHandle, root_id: i64, prefix: String) -> CmdResult<FolderListing> {
    blocking(app, move |st| st.list_folder(root_id, &prefix)).await
}
#[tauri::command]
fn set_rating(st: State<AppState>, id: i64, rating: Option<i64>) -> CmdResult<()> {
    st.set_rating(id, rating)
}
#[tauri::command]
async fn play_tracks(app: AppHandle, ids: Vec<i64>, start: usize) -> CmdResult<()> {
    blocking(app, move |st| st.play_tracks(&ids, start)).await
}
#[tauri::command]
async fn enqueue(app: AppHandle, ids: Vec<i64>, next: bool) -> CmdResult<()> {
    blocking(app, move |st| st.enqueue(&ids, next)).await
}
#[tauri::command]
async fn queue_view(app: AppHandle) -> CmdResult<QueueView> {
    blocking(app, |st| st.queue_view()).await
}
#[tauri::command]
async fn queue_jump(app: AppHandle, entry: u64) -> CmdResult<()> {
    blocking(app, move |st| st.queue_jump(entry)).await
}
#[tauri::command]
async fn queue_remove(app: AppHandle, entry: u64) -> CmdResult<()> {
    blocking(app, move |st| st.queue_remove(entry)).await
}
#[tauri::command]
async fn queue_move(app: AppHandle, entry: u64, to: usize) -> CmdResult<()> {
    blocking(app, move |st| st.queue_move(entry, to)).await
}
#[tauri::command]
fn queue_clear(st: State<AppState>) -> CmdResult<()> {
    st.queue_clear()
}
#[tauri::command]
fn set_shuffle(st: State<AppState>, on: bool) -> CmdResult<()> {
    st.set_shuffle(on)
}
#[tauri::command]
fn set_repeat(st: State<AppState>, repeat: Repeat) -> CmdResult<()> {
    st.set_repeat(repeat)
}
#[tauri::command]
async fn player_action(app: AppHandle, action: Action) -> CmdResult<String> {
    blocking(app, move |st| st.act(action)).await
}
#[tauri::command]
fn seek(st: State<AppState>, ms: u64) {
    st.seek(ms)
}
#[tauri::command]
fn set_volume(st: State<AppState>, volume: f32, muted: bool) -> CmdResult<()> {
    st.set_volume(volume, muted)
}
#[tauri::command]
fn now_playing(st: State<AppState>) -> NowState {
    st.now()
}
#[tauri::command]
fn set_eq(st: State<AppState>, eq: EqSettings) -> CmdResult<EqSettings> {
    st.set_eq(eq)
}
#[tauri::command]
fn eq_presets(st: State<AppState>) -> CmdResult<Vec<EqPreset>> {
    st.eq_presets()
}
#[tauri::command]
fn save_eq_preset(st: State<AppState>, name: String, preamp_db: f64, bands_db: [f64; 10]) -> CmdResult<()> {
    st.save_eq_preset(&name, preamp_db, bands_db)
}
#[tauri::command]
fn delete_eq_preset(st: State<AppState>, name: String) -> CmdResult<()> {
    st.delete_eq_preset(&name)
}
#[tauri::command]
async fn get_lyrics(app: AppHandle, track_id: i64) -> CmdResult<TrackLyrics> {
    blocking(app, move |st| st.lyrics(track_id)).await
}
#[tauri::command]
fn set_lyrics_offset(st: State<AppState>, track_id: i64, ms: i64) -> CmdResult<()> {
    st.set_lyrics_offset(track_id, ms)
}
#[tauri::command]
async fn read_tags(app: AppHandle, track_id: i64) -> CmdResult<TagView> {
    blocking(app, move |st| st.read_tags(track_id)).await
}
#[tauri::command]
async fn write_tags(app: AppHandle, track_id: i64, edit: TagEdit, backup: bool) -> CmdResult<TrackRow> {
    blocking(app, move |st| st.write_tags(track_id, &edit, backup)).await
}
#[tauri::command]
async fn rg_scan(app: AppHandle, ids: Option<Vec<i64>>) -> CmdResult<RgSummary> {
    blocking(app, move |st| st.rg_scan(ids)).await
}
#[tauri::command]
fn rg_progress(st: State<AppState>) -> Progress {
    st.rg_progress()
}
#[tauri::command]
async fn rg_write_tags(app: AppHandle, backup: bool) -> CmdResult<(usize, Vec<String>)> {
    blocking(app, move |st| st.rg_write_tags(backup)).await
}
#[tauri::command]
fn list_playlists(st: State<AppState>) -> CmdResult<Vec<PlaylistRow>> {
    st.playlists()
}
#[tauri::command]
async fn playlist_items(app: AppHandle, id: i64) -> CmdResult<Vec<PlaylistItem>> {
    blocking(app, move |st| st.playlist_items(id)).await
}
#[tauri::command]
fn create_playlist(st: State<AppState>, name: String, track_ids: Vec<i64>) -> CmdResult<i64> {
    st.create_playlist(&name, &track_ids)
}
#[tauri::command]
fn rename_playlist(st: State<AppState>, id: i64, name: String) -> CmdResult<()> {
    st.rename_playlist(id, &name)
}
#[tauri::command]
fn delete_playlist(st: State<AppState>, id: i64) -> CmdResult<()> {
    st.delete_playlist(id)
}
#[tauri::command]
fn add_to_playlist(st: State<AppState>, id: i64, track_ids: Vec<i64>) -> CmdResult<()> {
    st.add_to_playlist(id, &track_ids)
}
#[tauri::command]
fn reorder_playlist(st: State<AppState>, id: i64, order: Vec<usize>) -> CmdResult<()> {
    st.reorder_playlist(id, &order)
}
#[tauri::command]
async fn import_m3u8(app: AppHandle, path: String) -> CmdResult<(i64, usize, usize)> {
    blocking(app, move |st| st.import_m3u8(&path)).await
}
#[tauri::command]
async fn export_m3u8(app: AppHandle, id: i64, path: String) -> CmdResult<usize> {
    blocking(app, move |st| st.export_m3u8(id, &path)).await
}
#[tauri::command]
async fn diagnose_summary() -> CmdResult<DiagnoseSummary> {
    let r = tauri::async_runtime::spawn_blocking(diagnose).await.map_err(|e| e.to_string())?;
    Ok(DiagnoseSummary { ok: r.ok, passed: r.passed, total: r.checks.len(), text: r.to_text() })
}
#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> CmdResult<()> {
    let u = check_link(&url)?;
    app.opener().open_url(u, None::<&str>).map_err(|e| format!("Could not open the link: {e}"))
}
#[tauri::command]
fn toggle_mini(app: AppHandle) -> CmdResult<()> {
    toggle_mini_player(&app).map_err(|e| e.to_string())
}
#[tauri::command]
fn show_main(app: AppHandle) {
    focus_main(&app);
}

fn spawn_scan(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let _ = app.emit("tekmusic://event", UiEvent::Toast { ok: true, text: "Scanning your music folders...".into() });
        let ev = match st.scan_blocking() {
            Ok(r) => {
                let (a, u, m) = r.iter().fold((0, 0, 0), |acc, x| (acc.0 + x.added, acc.1 + x.updated, acc.2 + x.missing));
                let errs: usize = r.iter().map(|x| x.errors.len()).sum();
                UiEvent::Toast { ok: errs == 0, text: format!("Scan done: {a} added, {u} updated, {m} missing{}", if errs > 0 { format!(", {errs} unreadable") } else { String::new() }) }
            }
            Err(e) => UiEvent::Toast { ok: false, text: e },
        };
        let _ = app.emit("tekmusic://event", ev);
        let _ = app.emit("tekmusic://event", UiEvent::Library);
    });
}

/// Windows 11 paints a 1px border round frameless windows in the system accent colour.
/// DWMWA_COLOR_NONE (0xFFFFFFFE) switches it off. Windows 10 ignores the call; there
/// "shadow": false already removes the accent border.
#[cfg(target_os = "windows")]
fn remove_accent_border(win: &tauri::WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE};
    if let Ok(h) = win.hwnd() {
        let none: u32 = DWMWA_COLOR_NONE;
        unsafe {
            DwmSetWindowAttribute(h.0 as _, DWMWA_BORDER_COLOR as _, &none as *const u32 as _, std::mem::size_of::<u32>() as u32);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn remove_accent_border(_win: &tauri::WebviewWindow) {}

fn focus_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// The frameless, always-on-top mini-player (opens, or closes when it is already open).
fn toggle_mini_player(app: &AppHandle) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("mini") {
        return w.close();
    }
    let on_top = app.state::<AppState>().get_settings().mini_on_top;
    let w = WebviewWindowBuilder::new(app, "mini", WebviewUrl::App("index.html#mini".into()))
        .title("TekMusic Mini")
        .inner_size(420.0, 112.0)
        .min_inner_size(320.0, 112.0)
        .resizable(true)
        .decorations(false)
        .shadow(false)
        .always_on_top(on_top)
        .skip_taskbar(false)
        .build()?;
    remove_accent_border(&w);
    Ok(())
}

/// Runs a tray, media-key or mini-player action and tells the windows what happened.
pub(crate) fn perform(app: &AppHandle, a: Action) {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let r = app2.state::<AppState>().act(a);
        if let Err(text) = r {
            let _ = app2.emit("tekmusic://event", UiEvent::Toast { ok: false, text });
        }
        let _ = app2.emit("tekmusic://event", UiEvent::Library);
    });
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let h = app.handle();
    let pp = MenuItem::with_id(h, "playpause", "Play / Pause", true, None::<&str>)?;
    let next = MenuItem::with_id(h, "next", "Next", true, None::<&str>)?;
    let prev = MenuItem::with_id(h, "previous", "Previous", true, None::<&str>)?;
    let mini = MenuItem::with_id(h, "mini", "Mini-Player", true, None::<&str>)?;
    let show = MenuItem::with_id(h, "show", "Show TekMusic", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(h)?;
    let quit = MenuItem::with_id(h, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(h, &[&pp, &next, &prev, &mini, &show, &sep, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("TekMusic").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, ev| match ev.id().as_ref() {
        "playpause" => perform(app, Action::PlayPause),
        "next" => perform(app, Action::Next),
        "previous" => perform(app, Action::Previous),
        "mini" => {
            let _ = toggle_mini_player(app);
        }
        "show" => focus_main(app),
        "quit" => {
            app.state::<AppState>().shutdown();
            app.exit(0);
        }
        _ => {}
    })
    .on_tray_icon_event(|tray, ev| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
            focus_main(tray.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}

/// Moves engine events to the windows, the tray tooltip and the Windows media overlay.
fn start_pump(app: AppHandle) {
    std::thread::spawn(move || {
        let mut last: Option<media::MediaInfo> = None;
        let mut last_push = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(120));
            let st = app.state::<AppState>();
            for ev in st.pump() {
                let _ = app.emit("tekmusic://event", ev);
            }
            let now = st.now();
            let info = media::MediaInfo {
                title: now.track.as_ref().map(|t| t.title.clone()).unwrap_or_default(),
                artist: now.track.as_ref().map(|t| t.artist.clone()).unwrap_or_default(),
                album: now.track.as_ref().map(|t| t.album.clone()).unwrap_or_default(),
                duration_ms: now.status.duration_ms.unwrap_or(0),
                position_ms: now.status.position_ms,
                playing: now.status.playing,
                stopped: now.track.is_none(),
            };
            let changed = last.as_ref().map(|l| (l.title.as_str(), l.artist.as_str(), l.playing)) != Some((info.title.as_str(), info.artist.as_str(), info.playing));
            if changed || last_push.elapsed() > Duration::from_secs(5) {
                if changed {
                    if let Some(tray) = app.tray_by_id("main") {
                        let tip = if info.title.is_empty() { "TekMusic".to_string() } else { format!("TekMusic - {} - {}", info.artist, info.title) };
                        let _ = tray.set_tooltip(Some(tip.chars().take(120).collect::<String>()));
                    }
                }
                media::update(&app, info.clone());
                last = Some(info);
                last_push = Instant::now();
            }
        }
    });
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app: &AppHandle, _args, _cwd| focus_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .register_uri_scheme_protocol("tekart", |ctx, req| {
            let st = ctx.app_handle().state::<AppState>();
            match st.art_bytes(req.uri().path()) {
                Ok((bytes, mime)) => tauri::http::Response::builder().header("Content-Type", mime).header("Cache-Control", "max-age=31536000, immutable").body(bytes).unwrap(),
                Err(_) => tauri::http::Response::builder().status(404).body(Vec::new()).unwrap(),
            }
        })
        .setup(|app| {
            let paths = DataPaths::for_current_exe();
            let st = AppState::new(paths, false).map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            let settings = st.get_settings();
            app.manage(st);
            if let Some(w) = app.get_webview_window("main") {
                remove_accent_border(&w);
            }
            if let Err(e) = build_tray(app) {
                eprintln!("TekMusic: tray icon unavailable: {e}");
            }
            let note = if settings.media_keys {
                match media::init(app.handle()) {
                    Ok(n) => n,
                    Err(e) => format!("off: {e}"),
                }
            } else {
                "off in Settings".to_string()
            };
            app.state::<AppState>().set_media_note(note);
            start_pump(app.handle().clone());
            if settings.scan_on_start {
                spawn_scan(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } if w.label() == "main" => {
                if w.state::<AppState>().close_to_tray() {
                    api.prevent_close();
                    let _ = w.hide();
                }
            }
            WindowEvent::Destroyed if w.label() == "main" => {
                w.state::<AppState>().shutdown();
                w.app_handle().exit(0);
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_app_info, get_settings, save_settings, library_stats, list_roots, add_root, remove_root, rescan,
            search, count_tracks, list_tracks, all_track_ids, list_albums, album_tracks, list_artists, artist_tracks,
            list_folder, set_rating, play_tracks, enqueue, queue_view, queue_jump, queue_remove, queue_move, queue_clear,
            set_shuffle, set_repeat, player_action, seek, set_volume, now_playing, set_eq, eq_presets, save_eq_preset,
            delete_eq_preset, get_lyrics, set_lyrics_offset, read_tags, write_tags, rg_scan, rg_progress, rg_write_tags,
            list_playlists, playlist_items, create_playlist, rename_playlist, delete_playlist, add_to_playlist,
            reorder_playlist, import_m3u8, export_m3u8, diagnose_summary, open_external_url, toggle_mini, show_main
        ])
        .build(tauri::generate_context!())
        .expect("error while starting TekMusic");
    app.run(|app, ev| {
        if let RunEvent::Exit = ev {
            app.state::<AppState>().shutdown();
        }
    });
}

#[cfg(test)]
mod tests;
