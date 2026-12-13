//! Runs the real tekmusic-cli binary end to end.

use std::path::PathBuf;
use std::process::Command;

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tekmusic-cli"))
}
fn fx(n: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tekaudio-core/tests/fixtures").join(n)
}
fn run(c: &mut Command) -> (i32, String) {
    let o = c.output().unwrap();
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
}

#[test]
fn diagnose_passes_ten_of_ten_with_its_own_linked_crates() {
    let (code, out) = run(cli().arg("diagnose"));
    println!("{out}");
    assert!(out.contains("Result: 10/10 PASS"), "{out}");
    assert!(out.contains("tekmusic-cli"), "offline check names the binary: {out}");
    assert_eq!(code, 0);
}

#[test]
fn scan_search_probe_render_and_replaygain() {
    let d = tempfile::tempdir().unwrap();
    let music = d.path().join("Music/Album");
    std::fs::create_dir_all(&music).unwrap();
    for f in ["part1.flac", "part2.mp3", "part3.opus", "reference.wav"] {
        std::fs::copy(fx(f), music.join(f)).unwrap();
    }
    let db = d.path().join("lib.sqlite");
    let (c, o) = run(cli().args(["scan"]).arg(d.path().join("Music")).arg("--db").arg(&db));
    assert_eq!(c, 0, "{o}");
    assert!(o.contains("4 files, 4 added"), "{o}");
    let (c, o) = run(cli().args(["scan", "--all", "--db"]).arg(&db));
    assert!(c == 0 && o.contains("4 unchanged"), "{o}");
    let (c, o) = run(cli().args(["search", "part2", "--db"]).arg(&db));
    assert!(c == 0 && o.contains("1 result(s)"), "{o}");
    let (c, o) = run(cli().arg("probe").arg(fx("part1-aac.m4a")));
    assert!(c == 0 && o.to_lowercase().contains("aac") && o.contains("12011 frames"), "{o}");
    let (c, o) = run(cli().arg("probe").arg(fx("part1.flac")).arg("--json"));
    let v: serde_json::Value = serde_json::from_str(&o).unwrap();
    assert_eq!((c, v["audio"]["frames"].as_u64()), (0, Some(12011)));
    let wav = d.path().join("out.wav");
    let (c, o) = run(cli().arg("render").arg(&wav).arg(fx("part1.flac")).arg(fx("part2.flac")).arg(fx("part3.flac")).args(["--eq", "rock"]));
    assert!(c == 0 && o.contains("36000 frames") && o.contains("2 track change(s)"), "{o}");
    assert!(wav.exists());
    let (c, o) = run(cli().args(["render"]).arg(&wav).arg(fx("part1.flac")).args(["--eq", "nope"]));
    assert!(c == 2 && o.contains("unknown EQ preset"), "{o}");
    let target = music.join("reference.wav");
    let before = std::fs::read(&target).unwrap();
    let (c, o) = run(cli().arg("replaygain").arg(&target));
    assert!(c == 0 && o.contains("LUFS") && o.contains("Measured only"), "{o}");
    assert_eq!(std::fs::read(&target).unwrap(), before, "measuring never writes");
    let (c, o) = run(cli().args(["replaygain", "--library", "--db"]).arg(&db));
    assert!(o.contains("Saved to the library database: 1 track(s)") && o.contains("0.4 s"), "{o}");
    assert_eq!(c, 2, "short clips are reported as not measurable");
    let (c, o) = run(cli().arg("replaygain").arg(&target).arg("--write-tags"));
    assert!(c == 0 && o.contains("into 1 file(s)"), "{o}");
    let (c, o) = run(cli().arg("probe").arg(&target));
    assert!(c == 0 && o.contains("RG track:"), "{o}");
    let (c, o) = run(cli().arg("frobnicate"));
    assert!(c == 2 && o.contains("unknown command"), "{o}");
}
