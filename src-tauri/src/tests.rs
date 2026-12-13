//! The whole bridge, tested without a window: library, playback through the silent real-time
//! output, queue, settings, tags, ReplayGain, playlists, lyrics, art and the self-check.
use super::*;
use std::time::{Duration, Instant};
use tekmusic_core::tags::TagEdit;

fn fx(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../crates/tekaudio-core/tests/fixtures").join(n)
}

fn tagged(src: &str, dst: &Path, title: &str, album: &str, n: u32) {
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::copy(fx(src), dst).unwrap();
    let e = TagEdit { title: Some(title.into()), artist: Some("Tribe".into()), album: Some(album.into()), album_artist: Some("Tribe".into()), track_no: Some(n.to_string()), ..Default::default() };
    tekmusic_core::tags::write_tags(dst, &e, false).unwrap();
}

/// A library of 3 short FLAC parts (one album), 1 longer WAV and a cover, scanned.
fn setup() -> (tempfile::TempDir, AppState, Vec<i64>) {
    let d = tempfile::tempdir().unwrap();
    let music = d.path().join("Music");
    let alb = music.join("Tribe").join("Album");
    tagged("part1.flac", &alb.join("1.flac"), "One", "Album", 1);
    tagged("part2.flac", &alb.join("2.flac"), "Two", "Album", 2);
    tagged("part3.flac", &alb.join("3.flac"), "Three", "Album", 3);
    tagged("reference.wav", &music.join("Single").join("ref.wav"), "Reference", "Single", 1);
    std::fs::copy(fx("../../../../assets/icon.png"), alb.join("cover.png")).unwrap();
    std::fs::write(alb.join("2.lrc"), "[00:00.00]first\n[00:00.10]second\n").unwrap();
    let st = AppState::new(DataPaths::in_dir(d.path().join("data"), false), true).unwrap();
    st.add_root(music.to_str().unwrap()).unwrap();
    let rep = st.scan_blocking().unwrap();
    assert_eq!(rep[0].added, 4, "{rep:?}");
    let ids: Vec<i64> = st.album_tracks(st.list_albums(AlbumSort::Title, 0, 10).unwrap().iter().find(|a| a.title == "Album").unwrap().id).unwrap().iter().map(|t| t.id).collect();
    (d, st, ids)
}

fn pump_until(st: &AppState, secs: u64, mut done: impl FnMut(&[UiEvent]) -> bool) -> Vec<UiEvent> {
    let t = Instant::now();
    let mut all = Vec::new();
    while t.elapsed() < Duration::from_secs(secs) {
        all.extend(st.pump());
        if done(&all) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    all
}

#[test]
fn window_is_frameless_and_offline() {
    assert!(check_window_config(TAURI_CONF, CAPABILITIES).is_ok(), "{:?}", check_window_config(TAURI_CONF, CAPABILITIES));
    let bad = TAURI_CONF.replace("\"decorations\": false", "\"decorations\": true");
    assert!(check_window_config(&bad, CAPABILITIES).is_err());
    let leaky = TAURI_CONF.replace("connect-src ipc:", "connect-src https: ipc:");
    assert!(check_window_config(&leaky, CAPABILITIES).is_err());
    assert!(check_window_config(TAURI_CONF, &CAPABILITIES.replace("dialog:allow-open", "shell:allow-open")).is_err());
    let v: serde_json::Value = serde_json::from_str(TAURI_CONF).unwrap();
    assert_eq!(v["identifier"], "ae.overseer.tekmusic");
    assert_eq!(v["bundle"]["windows"]["nsis"]["installMode"], "currentUser");
}

#[test]
fn only_our_two_links_open() {
    assert!(check_link("https://github.com/Napistu69/TekMusic").is_ok());
    assert!(check_link("https://overseer.ae").is_ok());
    assert!(check_link("https://example.com").is_err());
    assert!(check_link("file:///C:/Windows").is_err());
}

#[test]
fn every_window_command_is_registered() {
    let api = include_str!("../../ui/src/lib/api.ts");
    let start = api.find("export const COMMANDS = [").unwrap();
    let end = start + api[start..].find("] as const").unwrap();
    let ui: std::collections::BTreeSet<String> = api[start..end].split('"').skip(1).step_by(2).map(String::from).collect();
    let src = include_str!("lib.rs");
    let h = src.find("generate_handler![").unwrap();
    let he = h + src[h..].find(']').unwrap();
    let rust: std::collections::BTreeSet<String> = src[h + 18..he].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
    assert_eq!(ui, rust, "ui/src/lib/api.ts COMMANDS and lib.rs generate_handler! must match");
    for c in &rust {
        assert!(src.contains(&format!("fn {c}(")), "command {c} has no function");
    }
}

#[test]
fn self_check_reports_ten_of_ten_for_the_app() {
    let r = diagnose();
    assert!(r.ok, "{}", r.to_text());
    assert!(r.to_text().contains("TekMusic.exe links"), "{}", r.to_text());
    let names = linked_crates();
    assert!(names.iter().any(|n| n == "tauri"));
    assert!(tekmusic_core::linked_names::forbidden_in(&names).is_empty(), "{:?}", tekmusic_core::linked_names::forbidden_in(&names));
}

#[test]
fn library_views_art_and_search() {
    let (_d, st, ids) = setup();
    let s = st.stats().unwrap();
    assert_eq!((s.tracks, s.albums), (4, 2));
    assert_eq!(st.search("thre", 10).unwrap()[0].id, ids[2]);
    assert_eq!(st.list_tracks(TrackSort::Title, false, 0, 10).unwrap().len(), 4);
    let roots = st.roots().unwrap();
    assert_eq!(st.list_folder(roots[0].id, "").unwrap().dirs, vec!["Single", "Tribe"]);
    let album = st.list_albums(AlbumSort::Title, 0, 10).unwrap().into_iter().find(|a| a.title == "Album").unwrap();
    let hash = album.art.expect("cover.png collected after the scan");
    let (bytes, mime) = st.art_bytes(&format!("/{hash}/128")).unwrap();
    assert!(mime == "image/webp" && bytes.len() > 100);
    assert!(st.art_bytes("/nothex/128").is_err());
    st.set_rating(ids[0], Some(9)).unwrap();
    assert_eq!(st.track(ids[0]).unwrap().unwrap().rating, Some(5));
}

#[test]
fn plays_an_album_gaplessly_through_the_queue() {
    let (_d, st, ids) = setup();
    st.play_tracks(&ids, 0).unwrap();
    let ev = pump_until(&st, 6, |e| e.contains(&UiEvent::QueueEnded));
    let started: Vec<i64> = ev.iter().filter_map(|e| if let UiEvent::TrackChanged { track_id, .. } = e { Some(*track_id) } else { None }).collect();
    assert_eq!(started, ids, "every track started once, in order: {ev:?}");
    assert!(ev.contains(&UiEvent::QueueEnded));
    for id in &ids {
        assert_eq!(st.track(*id).unwrap().unwrap().play_count, 1);
    }
    let now = st.now();
    assert_eq!(now.track.unwrap().id, ids[2], "queue cursor followed the engine");
    assert_eq!(st.queue_view().unwrap().cursor, Some(2));
}

#[test]
fn queue_controls_next_previous_and_repeat_one() {
    let (_d, st, ids) = setup();
    st.play_tracks(&ids, 0).unwrap();
    pump_until(&st, 3, |e| !e.is_empty());
    st.act(Action::Next).unwrap();
    pump_until(&st, 3, |e| e.iter().any(|x| matches!(x, UiEvent::TrackChanged { track_id, .. } if *track_id == ids[1])));
    assert_eq!(st.now().track.unwrap().id, ids[1]);
    st.act(Action::Previous).unwrap();
    pump_until(&st, 3, |e| e.iter().any(|x| matches!(x, UiEvent::TrackChanged { track_id, .. } if *track_id == ids[0])));
    assert_eq!(st.now().track.unwrap().id, ids[0]);
    // Repeat one: the same track starts again instead of moving on. (A change made in the last
    // 0.35 s of a song applies from the song after, since that much audio is already buffered;
    // these test clips are only 0.25 s long, so restart the track after switching.)
    st.set_repeat(Repeat::One).unwrap();
    let cur = st.queue_view().unwrap();
    st.queue_jump(cur.items[cur.cursor.unwrap()].entry).unwrap();
    let ev = pump_until(&st, 3, |e| e.iter().filter(|x| matches!(x, UiEvent::TrackChanged { .. })).count() >= 2);
    let started: Vec<i64> = ev.iter().filter_map(|e| if let UiEvent::TrackChanged { track_id, .. } = e { Some(*track_id) } else { None }).collect();
    assert!(started.len() >= 2 && started.iter().all(|t| *t == ids[0]), "{started:?}");
    st.set_repeat(Repeat::Off).unwrap();
    // Play next / remove / move / clear.
    st.enqueue(&[ids[2]], true).unwrap();
    let q = st.queue_view().unwrap();
    let c = q.cursor.unwrap();
    assert_eq!(q.items[c + 1].track.as_ref().unwrap().id, ids[2]);
    let e = q.items[c + 1].entry;
    st.queue_move(e, 0).unwrap();
    assert_eq!(st.queue_view().unwrap().items[0].entry, e);
    st.queue_remove(e).unwrap();
    assert!(st.queue_view().unwrap().items.iter().all(|i| i.entry != e));
    st.set_shuffle(true).unwrap();
    assert!(st.queue_view().unwrap().shuffle);
    st.queue_clear().unwrap();
    assert!(st.queue_view().unwrap().items.is_empty());
    assert!(st.act(Action::PlayPause).is_err(), "nothing to play");
}

#[test]
fn settings_and_queue_survive_a_restart() {
    let (d, st, ids) = setup();
    let mut s = st.get_settings();
    assert_eq!(s.theme, "ember");
    assert!(!s.update_check, "update check is off by default");
    s.theme = "TekTribe Ember".into();
    s.network_hosts = vec!["telemetry.example".into()];
    s.font_size = 99;
    let saved = st.save_settings(s).unwrap();
    assert_eq!((saved.theme.as_str(), saved.font_size, saved.network_hosts.len()), ("ember", 24, 0));
    let mut j = st.get_settings();
    j.theme = "jungle".into();
    st.save_settings(j).unwrap();
    st.set_volume(0.5, false).unwrap();
    st.play_tracks(&ids, 1).unwrap();
    st.player.pause();
    st.shutdown();
    drop(st);
    let st2 = AppState::new(DataPaths::in_dir(d.path().join("data"), false), true).unwrap();
    let s2 = st2.get_settings();
    assert_eq!((s2.theme.as_str(), s2.volume), ("jungle", 0.5));
    let q = st2.queue_view().unwrap();
    assert_eq!(q.items.len(), 3);
    assert_eq!(q.cursor, Some(1), "resumes at the same track");
}

#[test]
fn eq_presets_and_live_eq() {
    let (_d, st, _ids) = setup();
    let p = st.eq_presets().unwrap();
    assert_eq!(p.len(), 10);
    assert!(p.iter().any(|x| x.name == "Flat" && x.builtin));
    st.save_eq_preset("Mine", -1.0, [2.0; 10]).unwrap();
    assert!(st.save_eq_preset("rock", 0.0, [0.0; 10]).is_err(), "built-in names are taken");
    assert_eq!(st.eq_presets().unwrap().len(), 11);
    let eq = st.set_eq(EqSettings { enabled: true, preamp_db: 0.0, bands_db: [30.0; 10], auto_preamp: true, preset: "Mine".into() }).unwrap();
    assert_eq!(eq.bands_db, [12.0; 10], "clamped to +/-12 dB");
    assert!(st.get_settings().eq.enabled);
    st.delete_eq_preset("Mine").unwrap();
    assert_eq!(st.eq_presets().unwrap().len(), 10);
}

#[test]
fn tags_lyrics_replaygain_and_playlists() {
    let (d, st, ids) = setup();
    // Tags: explicit save, library refreshed.
    let v = st.read_tags(ids[0]).unwrap();
    assert_eq!(v.tags.title.as_deref(), Some("One"));
    assert!(v.backup_default);
    let row = st.write_tags(ids[0], &TagEdit { title: Some("Uno".into()), ..Default::default() }, true).unwrap();
    assert_eq!(row.title, "Uno");
    assert_eq!(st.search("uno", 5).unwrap()[0].id, ids[0]);
    assert!(PathBuf::from(format!("{}.bak", row.path)).exists() || std::fs::read_dir(PathBuf::from(&row.path).parent().unwrap()).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().ends_with(".bak")));
    // Lyrics from the .lrc sidecar, offset remembered.
    let l = st.lyrics(ids[1]).unwrap();
    assert_eq!(l.lyrics.unwrap().lines.len(), 2);
    st.set_lyrics_offset(ids[1], 750).unwrap();
    assert_eq!(st.lyrics(ids[1]).unwrap().offset_ms, 750);
    assert!(st.lyrics(ids[2]).unwrap().lyrics.is_none());
    // ReplayGain: database first, files only on request.
    let wav = st.search("reference", 1).unwrap()[0].clone();
    let before = std::fs::read(wav.file()).unwrap();
    let sum = st.rg_scan(None).unwrap();
    assert_eq!((sum.measured, sum.failed), (1, 3), "only the 0.75 s file is long enough to measure");
    assert!(st.track(wav.id).unwrap().unwrap().rg_track_gain.is_some());
    assert_eq!(std::fs::read(wav.file()).unwrap(), before, "scan never writes files");
    assert_eq!(st.rg_progress().total, 4);
    let (n, errs) = st.rg_write_tags(false).unwrap();
    assert_eq!((n, errs.len()), (1, 0));
    assert!(tekmusic_core::tags::read_tags(&wav.file()).unwrap().gain.track_gain.is_some());
    // Playlists: create, reorder, export, import.
    let pl = st.create_playlist("Road", &ids).unwrap();
    st.reorder_playlist(pl, &[2, 0]).unwrap();
    let items = st.playlist_items(pl).unwrap();
    assert_eq!(items.iter().map(|i| i.track.as_ref().unwrap().id).collect::<Vec<_>>(), vec![ids[2], ids[0]]);
    let out = d.path().join("Lists").join("road.m3u8");
    std::fs::create_dir_all(out.parent().unwrap()).unwrap();
    assert_eq!(st.export_m3u8(pl, out.to_str().unwrap()).unwrap(), 2);
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.starts_with("#EXTM3U") && text.contains("../Music/Tribe/Album/3.flac"), "{text}");
    std::fs::write(&out, format!("{text}../Music/gone.flac\n")).unwrap();
    let (id2, found, total) = st.import_m3u8(out.to_str().unwrap()).unwrap();
    assert_eq!((found, total), (2, 3));
    assert_eq!(st.playlists().unwrap().iter().find(|p| p.id == id2).unwrap().name, "road");
    st.rename_playlist(pl, "Road Trip").unwrap();
    st.delete_playlist(id2).unwrap();
    assert_eq!(st.playlists().unwrap().len(), 1);
    assert!(st.create_playlist("  ", &[]).is_err());
}
