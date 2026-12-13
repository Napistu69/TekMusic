//! Tiny built-in audio clips for the self-check (`--diagnose`): one continuous chirp cut into
//! three parts and encoded separately in each format (see scripts/make_fixtures.py).

pub const RATE: u32 = 48_000;
pub const PARTS: [u64; 3] = [12011, 11987, 12002];

pub struct Fixture {
    pub ext: &'static str,
    pub codec: &'static str,
    pub lossless: bool,
    pub parts: [&'static [u8]; 3],
}

macro_rules! fx {
    ($ext:literal, $codec:literal, $lossless:literal, $a:literal, $b:literal, $c:literal) => {
        Fixture {
            ext: $ext,
            codec: $codec,
            lossless: $lossless,
            parts: [
                include_bytes!(concat!("../tests/fixtures/", $a)),
                include_bytes!(concat!("../tests/fixtures/", $b)),
                include_bytes!(concat!("../tests/fixtures/", $c)),
            ],
        }
    };
}

pub fn all() -> Vec<Fixture> {
    let mut v = vec![
        fx!("wav", "PCM (WAV)", true, "part1.wav", "part2.wav", "part3.wav"),
        fx!("aiff", "PCM (AIFF)", true, "part1.aiff", "part2.aiff", "part3.aiff"),
        fx!("flac", "FLAC", true, "part1.flac", "part2.flac", "part3.flac"),
        fx!("m4a", "ALAC", true, "part1-alac.m4a", "part2-alac.m4a", "part3-alac.m4a"),
        fx!("mp3", "MP3", false, "part1.mp3", "part2.mp3", "part3.mp3"),
        fx!("ogg", "Vorbis", false, "part1.ogg", "part2.ogg", "part3.ogg"),
        fx!("m4a", "AAC-LC", false, "part1-aac.m4a", "part2-aac.m4a", "part3-aac.m4a"),
    ];
    if cfg!(feature = "opus") {
        v.push(fx!("opus", "Opus", false, "part1.opus", "part2.opus", "part3.opus"));
    }
    v
}

pub const REFERENCE_WAV: &[u8] = include_bytes!("../tests/fixtures/reference.wav");

/// Writes a fixture's three parts into `dir` and returns their paths.
pub fn write_parts(f: &Fixture, dir: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    let tag = f.codec.replace(|c: char| !c.is_ascii_alphanumeric(), "");
    let mut out = Vec::new();
    for (i, bytes) in f.parts.iter().enumerate() {
        let p = dir.join(format!("{tag}-part{}.{}", i + 1, f.ext));
        std::fs::write(&p, bytes)?;
        out.push(p);
    }
    Ok(out)
}
