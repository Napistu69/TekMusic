//! Library, scanner, tags, art, playlists, queue persistence, the 50k search benchmark and the
//! self-check, end to end on real (tiny) audio files.

use std::path::{Path, PathBuf};
use std::time::Instant;

use tekaudio_core::decode::{Decoder, Trim};
use tekaudio_core::GainInfo;
use tekmusic_core::art::ArtCache;
use tekmusic_core::db::{AlbumSort, Library, TrackRecord, TrackSort};
use tekmusic_core::queue::Queue;
use tekmusic_core::scanner::scan_root;
use tekmusic_core::tags::{read_tags, write_replaygain, write_tags, TagEdit};

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tekaudio-core/tests/fixtures").join(name)
}

fn pcm(p: &Path) -> Vec<f32> {
    Decoder::open(p, Trim::default()).unwrap().read_all().unwrap()
}

fn tagged_copy(src: &str, dst: &Path, title: &str, artist: &str, album: &str, track: u32) {
    std::fs::create_dir_all(dst.parent().unwrap()).unwrap();
    std::fs::copy(fx(src), dst).unwrap();
    let e = TagEdit {
        title: Some(title.into()),
        artist: Some(artist.into()),
        album: Some(album.into()),
        album_artist: Some(artist.into()),
        track_no: Some(track.to_string()),
        year: Some("2026".into()),
        genre: Some("Ambient".into()),
        ..Default::default()
    };
    write_tags(dst, &e, false).unwrap();
}

fn make_library(dir: &Path) -> PathBuf {
    let music = dir.join("Music");
    let alb = music.join("Björk").join("Homogenic");
    tagged_copy("part1.flac", &alb.join("01 Hunter.flac"), "Hunter", "Björk", "Homogenic", 1);
    tagged_copy("part2.flac", &alb.join("02 Jóga.flac"), "Jóga", "Björk", "Homogenic", 2);
    tagged_copy("part3.mp3", &alb.join("03 Unravel.mp3"), "Unravel", "Björk", "Homogenic", 3);
    let alb2 = music.join("Café Tacvba").join("Re");
    tagged_copy("part1.ogg", &alb2.join("01 El Aparato.ogg"), "El Aparato", "Café Tacvba", "Re", 1);
    tagged_copy("part2.opus", &alb2.join("02 La Ingrata.opus"), "La Ingrata", "Café Tacvba", "Re", 2);
    tagged_copy("part3-aac.m4a", &alb2.join("03 Las Flores.m4a"), "Las Flores", "Café Tacvba", "Re", 3);
    tagged_copy("part1-alac.m4a", &alb2.join("04 Esa Noche.m4a"), "Esa Noche", "Café Tacvba", "Re", 4);
    // A folder picture for Homogenic.
    let img = image::RgbImage::from_fn(600, 600, |x, y| image::Rgb([(x / 3) as u8, (y / 3) as u8, 0x41]));
    img.save(alb.join("cover.png")).unwrap();
    std::fs::write(alb.join("01 Hunter.lrc"), "[00:00.10]Hunter line").unwrap();
    std::fs::write(music.join("notes.txt"), "not music").unwrap();
    music
}

#[test]
fn scan_rescan_update_move_and_missing() {
    let d = tempfile::tempdir().unwrap();
    let music = make_library(d.path());
    let lib = Library::open(&d.path().join("data/library.sqlite")).unwrap();
    let root = lib.add_root(&music).unwrap();
    let rep = scan_root(&lib, root, &music, |_| {}).unwrap();
    assert_eq!((rep.files_seen, rep.added, rep.errors.len()), (7, 7, 0), "{:?}", rep.errors);
    let st = lib.stats().unwrap();
    assert_eq!((st.tracks, st.albums, st.artists), (7, 2, 2));

    let hunter = lib.search("hunt", 10).unwrap();
    assert_eq!(hunter.len(), 1);
    let h = &hunter[0];
    assert_eq!((h.artist.as_str(), h.album.as_str(), h.track_no, h.year), ("Björk", "Homogenic", 1, Some(2026)));
    assert_eq!((h.codec.as_str(), h.lossless, h.has_lrc), ("FLAC", true, true));
    assert_eq!(lib.search("cafe flores", 10).unwrap()[0].title, "Las Flores", "accent-folded multi-word search");
    let flores = &lib.search("flores", 10).unwrap()[0];
    assert_eq!(flores.codec, "AAC");
    assert_eq!(flores.duration_ms / 10, 25, "AAC length after gapless trim info ~250 ms");
    assert!(flores.duration_ms >= 240 && flores.duration_ms <= 280, "{}", flores.duration_ms);
    let noche = &lib.search("noche", 10).unwrap()[0];
    assert_eq!((noche.codec.as_str(), noche.lossless), ("ALAC", true));
    assert_eq!(lib.search("ingrata", 10).unwrap()[0].codec, "Opus");

    // Views
    let albums = lib.list_albums(AlbumSort::Title, 0, 100).unwrap();
    assert_eq!(albums.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(), vec!["Homogenic", "Re"]);
    assert_eq!(lib.album_tracks(albums[1].id).unwrap().iter().map(|t| t.track_no).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    let artists = lib.list_artists(0, 100).unwrap();
    assert_eq!(artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["Björk", "Café Tacvba"]);
    assert_eq!(lib.artist_tracks(artists[0].id).unwrap().len(), 3);
    let top = lib.list_folder(root, "").unwrap();
    assert_eq!(top.dirs, vec!["Björk", "Café Tacvba"]);
    let homo = lib.list_folder(root, "Björk/Homogenic").unwrap();
    assert_eq!(homo.tracks.len(), 3);
    assert_eq!(lib.list_tracks(TrackSort::Title, false, 0, 3).unwrap()[0].title, "El Aparato");
    assert_eq!(lib.list_tracks(TrackSort::Title, false, 5, 100).unwrap().len(), 2, "paging");

    // Rescan with nothing changed: a stat pass only.
    let t = Instant::now();
    let rep2 = scan_root(&lib, root, &music, |_| {}).unwrap();
    assert_eq!((rep2.unchanged, rep2.added, rep2.updated), (7, 0, 0));
    eprintln!("unchanged rescan of 7 files: {:?}", t.elapsed());

    // User data survives a retag and a move.
    let id = h.id;
    lib.record_play(id).unwrap();
    lib.set_rating(id, Some(5)).unwrap();
    let p = PathBuf::from(&h.path);
    write_tags(&p, &TagEdit { title: Some("Hunter (Remaster)".into()), ..Default::default() }, false).unwrap();
    let rep3 = scan_root(&lib, root, &music, |_| {}).unwrap();
    assert_eq!(rep3.updated, 1);
    let t1 = lib.track(id).unwrap().unwrap();
    assert_eq!((t1.title.as_str(), t1.play_count, t1.rating), ("Hunter (Remaster)", 1, Some(5)));
    assert!(lib.search("remaster", 5).unwrap().len() == 1 && lib.search("hunter", 5).unwrap()[0].id == id, "search row updated");
    let moved = music.join("Björk").join("Moved Hunter.flac");
    std::fs::rename(&p, &moved).unwrap();
    let rep4 = scan_root(&lib, root, &music, |_| {}).unwrap();
    assert_eq!((rep4.moved, rep4.added, rep4.missing), (1, 0, 0), "{rep4:?}");
    let t2 = lib.track(id).unwrap().unwrap();
    assert_eq!(t2.rel_path, "Björk/Moved Hunter.flac");
    assert_eq!(t2.play_count, 1, "play count followed the moved file");
    std::fs::remove_file(&moved).unwrap();
    let rep5 = scan_root(&lib, root, &music, |_| {}).unwrap();
    assert_eq!(rep5.missing, 1);
    assert!(lib.track(id).unwrap().unwrap().missing, "vanished files are marked, not deleted");
    assert!(lib.search("remaster", 5).unwrap().is_empty());
}

#[test]
fn album_art_from_folder_and_thumbnails() {
    let d = tempfile::tempdir().unwrap();
    let music = make_library(d.path());
    let lib = Library::open_in_memory().unwrap();
    let root = lib.add_root(&music).unwrap();
    scan_root(&lib, root, &music, |_| {}).unwrap();
    let cache = ArtCache::new(d.path().join("cache/art"));
    let t = &lib.search("unravel", 1).unwrap()[0];
    let h = cache.ensure_for_track(&lib, t.id).unwrap().expect("folder cover found");
    assert_eq!(lib.track(t.id).unwrap().unwrap().art.as_deref(), Some(h.as_str()));
    let (b, mime) = cache.thumbnail(&h, 100).unwrap();
    assert_eq!(mime, "image/webp");
    let img = image::load_from_memory(&b).unwrap();
    assert_eq!((img.width(), img.height()), (128, 128), "rounded up to the 128 px size");
    assert!(d.path().join("cache/art").join(&h).join("128.webp").exists(), "thumbnail cached on disk");
    let album = lib.list_albums(AlbumSort::Title, 0, 10).unwrap().into_iter().find(|a| a.title == "Homogenic").unwrap();
    assert_eq!(album.art.as_deref(), Some(h.as_str()), "album picks up the art");
    let other = &lib.search("aparato", 1).unwrap()[0];
    assert_eq!(cache.ensure_for_track(&lib, other.id).unwrap(), None, "no art, no error");
    assert!(cache.thumbnail("zz", 64).is_err());
}

#[test]
fn tag_round_trip_every_format_keeps_audio_identical() {
    let d = tempfile::tempdir().unwrap();
    for f in ["part1.flac", "part1.mp3", "part1.ogg", "part1.opus", "part1-aac.m4a", "part1-alac.m4a", "part1.wav", "part1.aiff"] {
        let p = d.path().join(f);
        std::fs::copy(fx(f), &p).unwrap();
        let before = pcm(&p);
        let edit = TagEdit {
            title: Some("Ünïcødé ✓ Title".into()),
            artist: Some("Napištu".into()),
            album: Some("Sovereign Sound".into()),
            album_artist: Some("TekTribe".into()),
            genre: Some("Ambient".into()),
            year: Some("2026".into()),
            track_no: Some("3".into()),
            disc_no: Some("2".into()),
            lyrics: Some("[00:01.00]Line one".into()),
            ..Default::default()
        };
        let rep = write_tags(&p, &edit, true).unwrap();
        let t = read_tags(&p).unwrap();
        assert_eq!(t.title.as_deref(), Some("Ünïcødé ✓ Title"), "{f}");
        assert_eq!(t.artist.as_deref(), Some("Napištu"), "{f}");
        assert_eq!(t.album.as_deref(), Some("Sovereign Sound"), "{f}");
        assert_eq!(t.album_artist.as_deref(), Some("TekTribe"), "{f}");
        assert_eq!((t.track_no, t.disc_no, t.year), (Some(3), Some(2), Some(2026)), "{f}");
        assert_eq!(t.lyrics.as_deref(), Some("[00:01.00]Line one"), "{f}");
        let after = pcm(&p);
        assert_eq!(before, after, "{f}: audio must be bit-identical after writing tags");
        let bak = PathBuf::from(rep.backup.expect("backup requested"));
        assert!(bak.exists() && bak.to_string_lossy().ends_with(".bak"), "{f}");
        // Clearing a field removes it.
        write_tags(&p, &TagEdit { genre: Some(String::new()), ..Default::default() }, false).unwrap();
        assert_eq!(read_tags(&p).unwrap().genre, None, "{f}");
    }
    let leftovers: Vec<_> = std::fs::read_dir(d.path()).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().contains(".tekmusic-")).collect();
    assert!(leftovers.is_empty(), "no temp files left behind");
}

#[test]
fn failed_tag_write_leaves_the_file_untouched() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.flac");
    std::fs::copy(fx("part1.flac"), &p).unwrap();
    let before = std::fs::read(&p).unwrap();
    let err = write_tags(&p, &TagEdit { title: Some("X".into()), year: Some("next year".into()), ..Default::default() }, true).unwrap_err();
    assert!(err.contains("year"), "{err}");
    assert_eq!(std::fs::read(&p).unwrap(), before, "original untouched");
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1, "no temp or backup files");
}

#[test]
fn replaygain_written_only_on_request_flac_and_opus_r128() {
    let d = tempfile::tempdir().unwrap();
    let g = GainInfo { track_gain: Some(-3.2), track_peak: Some(0.987654), album_gain: Some(-4.5), album_peak: Some(0.99) };
    let flac = d.path().join("a.flac");
    std::fs::copy(fx("part1.flac"), &flac).unwrap();
    assert_eq!(read_tags(&flac).unwrap().gain_tag, None);
    write_replaygain(&flac, &g, false).unwrap();
    let t = read_tags(&flac).unwrap();
    assert_eq!(t.gain_tag.as_deref(), Some("replaygain"));
    assert_eq!(t.gain, g);
    let opus = d.path().join("a.opus");
    std::fs::copy(fx("part1.opus"), &opus).unwrap();
    write_replaygain(&opus, &g, false).unwrap();
    let t = read_tags(&opus).unwrap();
    assert_eq!(t.gain_tag.as_deref(), Some("r128"), "Opus uses R128_* tags");
    assert!((t.gain.track_gain.unwrap() + 3.2).abs() < 0.01, "{:?}", t.gain);
    assert!((t.gain.album_gain.unwrap() + 4.5).abs() < 0.01);
    let mp3 = d.path().join("a.mp3");
    std::fs::copy(fx("part1.mp3"), &mp3).unwrap();
    write_replaygain(&mp3, &g, false).unwrap();
    assert_eq!(read_tags(&mp3).unwrap().gain, g);
}

#[test]
fn playlists_m3u8_import_export_and_missing_files_kept() {
    let d = tempfile::tempdir().unwrap();
    let music = make_library(d.path());
    let lib = Library::open_in_memory().unwrap();
    let root = lib.add_root(&music).unwrap();
    scan_root(&lib, root, &music, |_| {}).unwrap();
    let pl_dir = d.path().join("Playlists");
    std::fs::create_dir_all(&pl_dir).unwrap();
    let a = lib.search("hunter", 1).unwrap()[0].clone();
    let b = lib.search("flores", 1).unwrap()[0].clone();
    let text = format!("#EXTM3U\n#EXTINF:1,x\n../Music/Björk/Homogenic/01 Hunter.flac\n{}\n../Gone/missing.flac\n", b.path);
    std::fs::write(pl_dir.join("mix.m3u8"), &text).unwrap();
    let entries = tekmusic_core::m3u::parse(&std::fs::read_to_string(pl_dir.join("mix.m3u8")).unwrap(), &pl_dir);
    let id = lib.create_playlist("Mix").unwrap();
    let mut items = Vec::new();
    for e in &entries {
        let t = lib.find_track_by_path(&e.path).unwrap();
        items.push((t.map(|t| t.id), Some(e.raw.clone())));
    }
    lib.set_playlist_items(id, &items).unwrap();
    let got = lib.playlist_items(id).unwrap();
    assert_eq!(got.len(), 3);
    assert_eq!(got[0].track.as_ref().unwrap().id, a.id);
    assert_eq!(got[1].track.as_ref().unwrap().id, b.id);
    assert!(got[2].track.is_none() && got[2].raw_path.as_deref() == Some("../Gone/missing.flac"), "unmatched entry kept");
    lib.add_to_playlist(id, &[a.id]).unwrap();
    assert_eq!(lib.playlists().unwrap()[0].count, 4);
    // Export: relative paths that resolve back to the same files.
    let paths: Vec<PathBuf> = got.iter().filter_map(|i| i.track.as_ref().map(|t| t.file())).collect();
    let w: Vec<tekmusic_core::m3u::WriteItem> = paths.iter().map(|p| tekmusic_core::m3u::WriteItem { path: p, duration_ms: None, artist: None, title: None }).collect();
    let out = tekmusic_core::m3u::write(&w, &pl_dir, true);
    let back = tekmusic_core::m3u::parse(&out, &pl_dir);
    assert_eq!(back.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), paths);
    lib.rename_playlist(id, "Night Mix").unwrap();
    assert_eq!(lib.playlists().unwrap()[0].name, "Night Mix");
    lib.delete_playlist(id).unwrap();
    assert!(lib.playlists().unwrap().is_empty());
}

#[test]
fn queue_and_settings_persist_in_the_database() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.sqlite");
    let mut q = Queue::new();
    q.set_tracks(&[5, 6, 7, 8], 2);
    q.set_shuffle(true);
    {
        let lib = Library::open(&path).unwrap();
        lib.save_queue(&q, 42_000).unwrap();
        lib.save_eq_preset("Mine", -2.0, &[1.0; 10]).unwrap();
    }
    let lib = Library::open(&path).unwrap();
    let (r, pos) = lib.load_queue().unwrap().unwrap();
    assert_eq!((r, pos), (q, 42_000));
    assert_eq!(lib.eq_presets().unwrap(), vec![("Mine".to_string(), -2.0, [1.0; 10])]);
}

/// The brief's measured target: search-as-you-type under 50 ms at 50,000 tracks.
#[test]
fn fts5_search_benchmark_50k_tracks() {
    let lib = Library::open_in_memory().unwrap();
    assert!(lib.has_fts5());
    let root = lib.add_root(Path::new("/bench")).unwrap();
    let words = ["Velvet", "Echo", "Midnight", "Café", "Björk", "Tōkyō", "River", "Glass", "Ember", "Jungle", "Static", "Halo", "Orbit", "Dune", "Saffron", "Copper"];
    let t = Instant::now();
    lib.write_batch(|lib| {
        for i in 0..50_000usize {
            let w = |k: usize| words[(i * 7 + k * 13 + i / (k + 3)) % words.len()];
            lib.upsert_track(&TrackRecord {
                root_id: root,
                rel_path: format!("artist{}/album{}/{i:05}.flac", i % 2500, i % 5000),
                title: format!("{} {} {}", w(1), w(2), i % 1000),
                artist: Some(format!("{} {}", w(3), i % 2500)),
                album: Some(format!("{} {}", w(4), i % 5000)),
                genre: Some(w(5).to_string()),
                duration_ms: 180_000,
                codec: "FLAC".into(),
                container: "flac".into(),
                lossless: true,
                disc_no: 1,
                track_no: (i % 12) as i64 + 1,
                ..Default::default()
            })?;
        }
        Ok(())
    })
    .unwrap();
    lib.refresh_aggregates().unwrap();
    let insert = t.elapsed();
    assert_eq!(lib.count_tracks().unwrap(), 50_000);
    let mut report = Vec::new();
    for q in ["m", "mi", "mid", "midn", "velvet ec", "cafe", "bjork 12", "tokyo", "zzzz"] {
        let mut times = Vec::new();
        let mut n = 0;
        for _ in 0..9 {
            let t = Instant::now();
            n = lib.search(q, 50).unwrap().len();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let median = times[4];
        report.push(format!("{q:>10}: {n:>2} rows, median {median:6.2} ms, max {:6.2} ms", times[8]));
        assert!(median < 50.0, "search '{q}' median {median:.2} ms >= 50 ms");
    }
    let t = Instant::now();
    let page = lib.list_tracks(TrackSort::Title, false, 20_000, 200).unwrap();
    let page_ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(page.len(), 200);
    let t = Instant::now();
    let albums = lib.list_albums(AlbumSort::Artist, 0, 100).unwrap();
    let album_ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(albums.len(), 100);
    eprintln!("50k insert + FTS rows: {insert:?}\n{}\ntrack page (200 @ offset 20k): {page_ms:.2} ms; album grid (100): {album_ms:.2} ms", report.join("\n"));
    assert!(lib.search("cafe", 5).unwrap().iter().all(|t| [&t.title, &t.artist, &t.album].iter().any(|s| s.contains("Café"))));
}

fn linked_for(pkg: &str) -> Vec<String> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let host = if cfg!(windows) { "x86_64-pc-windows-msvc" } else { "x86_64-unknown-linux-gnu" };
    tekmusic_core::linked_names::metadata_linked_names(&manifest, host, pkg).unwrap()
}

#[test]
fn no_network_crates_in_the_engine_and_library() {
    for pkg in ["tekaudio-core", "tekmusic-core"] {
        let names = linked_for(pkg);
        assert!(names.contains(&"symphonia".to_string()) || pkg == "tekmusic-core");
        assert!(tekmusic_core::linked_names::forbidden_in(&names).is_empty(), "{pkg}: {:?}", tekmusic_core::linked_names::forbidden_in(&names));
    }
    let fake = vec!["serde".to_string(), "reqwest".to_string()];
    assert_eq!(tekmusic_core::linked_names::forbidden_in(&fake), vec!["reqwest".to_string()]);
}

#[test]
fn self_check_passes_ten_of_ten() {
    let linked = linked_for("tekmusic-core");
    let rep = tekmusic_core::diagnose::run_diagnostics(&tekmusic_core::diagnose::Context { linked_crates: Some(&linked), exe_name: "tekmusic-core" });
    eprintln!("{}", rep.to_text());
    assert_eq!(rep.checks.len(), 10);
    assert!(rep.ok, "{}", rep.to_text());
    let no_list = tekmusic_core::diagnose::run_diagnostics(&tekmusic_core::diagnose::Context { linked_crates: None, exe_name: "x" });
    assert!(!no_list.checks[9].ok, "the offline check refuses to pass blind");
}

#[test]
fn replaygain_scan_saves_to_database_only_until_write_is_asked() {
    let d = tempfile::tempdir().unwrap();
    let music = d.path().join("Music");
    // reference.wav is 0.75 s: long enough for an R128 gating block. The 0.25 s parts are not.
    for (dir, n) in [("A", 2), ("B", 1)] {
        for k in 0..n {
            let p = music.join(dir).join(format!("{k}.wav"));
            tagged_copy("reference.wav", &p, &format!("{dir}{k}"), "X", dir, k + 1);
        }
    }
    tagged_copy("part1.flac", &music.join("C").join("short.flac"), "Short", "X", "C", 1);
    let lib = Library::open_in_memory().unwrap();
    let root = lib.add_root(&music).unwrap();
    scan_root(&lib, root, &music, |_| {}).unwrap();
    let ids = lib.all_track_ids(TrackSort::Title).unwrap();
    let jobs = tekmusic_core::rgscan::jobs_for_tracks(&lib, &ids).unwrap();
    let wav = lib.search("a0", 1).unwrap()[0].file();
    let before = std::fs::read(&wav).unwrap();
    let res = tekmusic_core::rgscan::measure(&jobs, |_, _| {});
    assert_eq!(res.len(), 4);
    let short = res.iter().find(|r| r.path.ends_with("short.flac")).unwrap();
    assert!(short.error.as_deref().unwrap().contains("0.4 s") && short.gain.track_gain.is_none(), "too-short file is reported, not given a fake gain");
    let good: Vec<_> = res.iter().filter(|r| r.error.is_none()).collect();
    assert_eq!(good.len(), 3);
    // A half-scale stereo chirp (300-3000 Hz, where K-weighting lifts it): about -4.5 LUFS.
    for r in &good {
        let l = r.lufs.unwrap();
        assert!((-8.0..-3.0).contains(&l), "{r:?}");
        assert!((r.gain.track_gain.unwrap() - (-18.0 - l)).abs() < 0.01, "RG 2.0 reference is -18 LUFS");
        assert!(r.gain.track_gain.is_some() && r.gain.album_gain.is_some(), "{r:?}");
    }
    let a: Vec<_> = good.iter().filter(|r| Path::new(&r.path).parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("A")).collect();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].gain.album_gain, a[1].gain.album_gain, "one album gain per album");
    assert_eq!(tekmusic_core::rgscan::save_to_library(&lib, &res).unwrap(), 3);
    let t = lib.search("a0", 1).unwrap()[0].clone();
    assert_eq!(t.rg_source.as_deref(), Some("scan"));
    assert!(t.rg_track_gain.is_some());
    assert_eq!(std::fs::read(&wav).unwrap(), before, "scan alone never changes the file");
    let (n, errs) = tekmusic_core::rgscan::write_to_files(&res, false);
    assert_eq!((n, errs.len()), (3, 0), "{errs:?}");
    assert_eq!(read_tags(&wav).unwrap().gain, t.gain_info());
}
