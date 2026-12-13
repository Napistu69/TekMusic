//! tekmusic-cli: the TekMusic engine and library without the window. Offline, no telemetry.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tekmusic_core::audio::{self, EqSettings, Source, EQ_PRESETS};
use tekmusic_core::db::Library;
use tekmusic_core::paths::{strip_windows_verbatim, DataPaths};
use tekmusic_core::{diagnose, rgscan, scanner, tags};

const LINKED: &str = include_str!(concat!(env!("OUT_DIR"), "/linked-crates.txt"));

const HELP: &str = "tekmusic-cli - TekMusic without the window (offline, MIT)

USAGE:
  tekmusic-cli scan <folder>... [--db FILE]        add folders to the library and scan them
  tekmusic-cli scan --all [--db FILE]              rescan every library folder
  tekmusic-cli probe <file> [--json]               show format, length, gapless info and tags
  tekmusic-cli search <words> [--limit N] [--db FILE]
  tekmusic-cli render <out.wav> <file>... [--float] [--eq PRESET]
                                                   play files gaplessly into a WAV (no sound card)
  tekmusic-cli replaygain <file>... [--album] [--write-tags] [--backup]
  tekmusic-cli replaygain --library [--write-tags] [--backup] [--db FILE]
                                                   measure loudness (EBU R128); tags are written
                                                   only with --write-tags
  tekmusic-cli diagnose                            the 10-point self-check (exit 0 = all pass)
  tekmusic-cli --version

The library lives in %APPDATA%\\TekTribe\\TekMusic (or ./data next to the program when a file
named 'portable' sits beside it). --db points at another library file.";

struct Args {
    pos: Vec<String>,
    flags: Vec<String>,
    db: Option<PathBuf>,
    limit: usize,
    eq: Option<String>,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args { pos: vec![], flags: vec![], db: None, limit: 25, eq: None };
    let mut it = args.iter();
    while let Some(s) = it.next() {
        match s.as_str() {
            "--db" => a.db = Some(PathBuf::from(it.next().ok_or("--db needs a file")?)),
            "--limit" => a.limit = it.next().ok_or("--limit needs a number")?.parse().map_err(|_| "--limit needs a number")?,
            "--eq" => a.eq = Some(it.next().ok_or("--eq needs a preset name")?.clone()),
            f if f.starts_with("--") => a.flags.push(f.to_string()),
            p => a.pos.push(p.to_string()),
        }
    }
    Ok(a)
}

impl Args {
    fn has(&self, f: &str) -> bool {
        self.flags.iter().any(|x| x == f)
    }
    fn library(&self) -> Result<Library, String> {
        let path = match &self.db {
            Some(p) => p.clone(),
            None => {
                let d = DataPaths::for_current_exe();
                d.ensure().map_err(|e| format!("cannot create {}: {e}", d.root.display()))?;
                d.db
            }
        };
        Library::open(&path)
    }
}

fn mins(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn cmd_scan(a: &Args) -> Result<(), String> {
    let lib = a.library()?;
    if a.has("--all") {
        for r in scanner::scan_all(&lib, |_| {}) {
            print_scan(&r?);
        }
    } else {
        if a.pos.is_empty() {
            return Err("scan needs at least one folder (or --all)".into());
        }
        for f in &a.pos {
            let p = std::fs::canonicalize(f).map_err(|e| format!("{f}: {e}"))?;
            // Windows canonicalize returns `\\?\C:\...`; store the plain `C:\...` form.
            let p = strip_windows_verbatim(&p);
            if !p.is_dir() {
                return Err(format!("{f} is not a folder"));
            }
            let id = lib.add_root(&p)?;
            print_scan(&scanner::scan_root(&lib, id, &p, |_| {})?);
        }
    }
    let s = lib.stats()?;
    println!("Library: {} tracks, {} albums, {} artists, {} total{}", s.tracks, s.albums, s.artists, mins(s.duration_ms), if s.missing > 0 { format!(", {} missing", s.missing) } else { String::new() });
    Ok(())
}

fn print_scan(r: &scanner::ScanReport) {
    println!("{}: {} files, {} added, {} updated, {} unchanged, {} moved, {} missing ({} ms)", r.root, r.files_seen, r.added, r.updated, r.unchanged, r.moved, r.missing, r.elapsed_ms);
    for e in r.errors.iter().take(20) {
        println!("  ! {e}");
    }
    if r.errors.len() > 20 {
        println!("  ... and {} more", r.errors.len() - 20);
    }
}

fn cmd_probe(a: &Args) -> Result<(), String> {
    let f = a.pos.first().ok_or("probe needs a file")?;
    let p = Path::new(f);
    let info = audio::probe(p).map_err(|e| e.to_string())?;
    let t = tags::read_tags(p)?;
    if a.has("--json") {
        println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "audio": info, "tags": t })).unwrap());
        return Ok(());
    }
    println!("File:      {}", p.display());
    println!("Format:    {} in {} ({} Hz, {} ch{})", info.codec, info.container, info.sample_rate, info.channels, info.bits_per_sample.map(|b| format!(", {b}-bit")).unwrap_or_default());
    println!("Length:    {} ({} frames, gapless)", info.duration_ms().map(|d| format!("{:.3} s", d as f64 / 1000.0)).unwrap_or("unknown".into()), info.frames.map(|f| f.to_string()).unwrap_or("?".into()));
    let opt = |v: Option<u32>| v.map(|x| x.to_string()).unwrap_or_else(|| "none".into());
    println!("Gapless:   delay {} / padding {}", opt(info.native_delay), opt(info.native_padding));
    let show = |k: &str, v: Option<String>| {
        if let Some(v) = v {
            println!("{k:<10} {v}");
        }
    };
    show("Title:", t.title.clone());
    show("Artist:", t.artist.clone());
    show("Album:", t.album.clone());
    show("Album art.:", t.album_artist.clone());
    show("Year:", t.year.map(|y| y.to_string()));
    show("Track:", t.track_no.map(|n| n.to_string()));
    show("Genre:", t.genre.clone());
    show("RG track:", t.gain.track_gain.map(audio::loudness::format_gain));
    show("RG album:", t.gain.album_gain.map(audio::loudness::format_gain));
    println!("Lyrics:    {}", if t.lyrics.is_some() { "embedded" } else if tekmusic_core::lrc::sidecar_path(p).exists() { ".lrc file" } else { "none" });
    Ok(())
}

fn cmd_search(a: &Args) -> Result<(), String> {
    if a.pos.is_empty() {
        return Err("search needs some words".into());
    }
    let lib = a.library()?;
    let t = std::time::Instant::now();
    let rows = lib.search(&a.pos.join(" "), a.limit)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    for r in &rows {
        println!("{:>6}  {} - {} [{}] {}", r.id, r.artist, r.title, r.album, mins(r.duration_ms));
    }
    println!("{} result(s) in {ms:.1} ms", rows.len());
    Ok(())
}

fn cmd_render(a: &Args) -> Result<(), String> {
    if a.pos.len() < 2 {
        return Err("render needs an output .wav and at least one input file".into());
    }
    let out = PathBuf::from(&a.pos[0]);
    let mut eq = EqSettings::default();
    if let Some(name) = &a.eq {
        let p = EQ_PRESETS.iter().find(|p| p.0.eq_ignore_ascii_case(name)).ok_or_else(|| format!("unknown EQ preset '{name}'. Presets: {}", EQ_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))?;
        eq = EqSettings::from_preset(p.0).unwrap_or(eq);
    }
    let sources: Vec<Source> = a.pos[1..].iter().enumerate().map(|(i, f)| Source::new(f, i as u64 + 1)).collect();
    let r = audio::pipeline::render_to_wav(&sources, &out, a.has("--float"), eq).map_err(|e| e.to_string())?;
    for e in &r.errors {
        println!("  ! {}: {}", e.path, e.message);
    }
    println!("Wrote {} ({} frames, {:.3} s at {} Hz, {} ch, {} track change(s))", out.display(), r.frames, r.frames as f64 / r.rate as f64, r.rate, r.channels, r.boundaries.len().saturating_sub(1));
    if r.errors.is_empty() { Ok(()) } else { Err(format!("{} file(s) could not be played", r.errors.len())) }
}

fn cmd_replaygain(a: &Args) -> Result<(), String> {
    let lib_mode = a.has("--library");
    let lib = if lib_mode { Some(a.library()?) } else { None };
    let jobs = match &lib {
        Some(l) => rgscan::jobs_for_tracks(l, &l.all_track_ids(tekmusic_core::db::TrackSort::Album)?)?,
        None => {
            if a.pos.is_empty() {
                return Err("replaygain needs files (or --library)".into());
            }
            rgscan::jobs_for_files(&a.pos.iter().map(PathBuf::from).collect::<Vec<_>>(), a.has("--album"))
        }
    };
    let res = rgscan::measure(&jobs, |_, _| {});
    let mut failed = 0;
    for r in &res {
        match &r.error {
            Some(e) => {
                failed += 1;
                println!("  ! {}: {e}", r.path);
            }
            None => println!(
                "{:>8.2} LUFS  track {}  peak {}{}  {}",
                r.lufs.unwrap_or(f64::NAN),
                r.gain.track_gain.map(audio::loudness::format_gain).unwrap_or_default(),
                r.gain.track_peak.map(audio::loudness::format_peak).unwrap_or_default(),
                r.gain.album_gain.map(|g| format!("  album {}", audio::loudness::format_gain(g))).unwrap_or_default(),
                r.path
            ),
        }
    }
    if let Some(l) = &lib {
        println!("Saved to the library database: {} track(s). Your files were not changed.", rgscan::save_to_library(l, &res)?);
    }
    if a.has("--write-tags") {
        let (n, errs) = rgscan::write_to_files(&res, a.has("--backup"));
        for e in &errs {
            println!("  ! {e}");
        }
        println!("Wrote ReplayGain tags into {n} file(s){}.", if a.has("--backup") { " (with .bak copies)" } else { "" });
    } else if !lib_mode {
        println!("Measured only. Add --write-tags to save these values into the files.");
    }
    if failed > 0 { Err(format!("{failed} file(s) could not be measured")) } else { Ok(()) }
}

fn linked() -> Vec<String> {
    LINKED.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect()
}

fn run(args: &[String]) -> Result<bool, String> {
    let Some(cmd) = args.first() else {
        println!("{HELP}");
        return Ok(true);
    };
    let a = parse(&args[1..])?;
    match cmd.as_str() {
        "scan" => cmd_scan(&a)?,
        "probe" => cmd_probe(&a)?,
        "search" => cmd_search(&a)?,
        "render" => cmd_render(&a)?,
        "replaygain" | "rg" => cmd_replaygain(&a)?,
        "diagnose" => {
            let names = linked();
            let rep = diagnose::run_diagnostics(&diagnose::Context { linked_crates: Some(&names), exe_name: "tekmusic-cli" });
            print!("{}", rep.to_text());
            return Ok(rep.ok);
        }
        "--version" | "-V" | "version" => println!("tekmusic-cli {}", tekmusic_core::VERSION),
        "--help" | "-h" | "help" => println!("{HELP}"),
        other => return Err(format!("unknown command '{other}'. Try: tekmusic-cli --help")),
    }
    Ok(true)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("tekmusic-cli: {e}");
            ExitCode::from(2)
        }
    }
}
