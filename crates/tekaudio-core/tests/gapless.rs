//! Gapless acceptance test with the offline null sink (no sound card needed).
//!
//! One continuous chirp was cut into three parts and each part encoded separately. Rendering
//! part1 -> part2 -> part3 must give back the original signal: exactly the same length, no
//! gap or overlap at either boundary (a one-sample slip makes the error jump), and within codec
//! tolerance everywhere.

use std::path::PathBuf;
use tekaudio_core::decode::{Decoder, Trim};
use tekaudio_core::eq::EqSettings;
use tekaudio_core::pipeline::{render_to_vec, Source};

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn reference() -> Vec<f32> {
    Decoder::open(&fx("reference.wav"), Trim::default()).unwrap().read_all().unwrap()
}

const PARTS: [u64; 3] = [12011, 11987, 12002];

pub struct Stats {
    pub len_diff: i64,
    pub rms: f64,
    pub max_err: f64,
    pub boundary_rms: [f64; 2],
}

fn compare(got: &[f32], want: &[f32], ch: usize) -> Stats {
    let n = got.len().min(want.len());
    let mut sum = 0.0;
    let mut max_err = 0f64;
    for i in 0..n {
        let e = (got[i] - want[i]) as f64;
        sum += e * e;
        max_err = max_err.max(e.abs());
    }
    let mut b = [0.0; 2];
    let mut at = 0u64;
    for (k, p) in PARTS[..2].iter().enumerate() {
        at += p;
        let lo = ((at - 256) as usize) * ch;
        let hi = (((at + 256) as usize) * ch).min(n);
        let s: f64 = (lo..hi).map(|i| ((got[i] - want[i]) as f64).powi(2)).sum();
        b[k] = (s / (hi - lo) as f64).sqrt();
    }
    Stats { len_diff: got.len() as i64 / ch as i64 - want.len() as i64 / ch as i64, rms: (sum / n as f64).sqrt(), max_err, boundary_rms: b }
}

fn render(parts: &[PathBuf], trims: [Trim; 3]) -> (Vec<f32>, tekaudio_core::pipeline::RenderReport) {
    let sources: Vec<Source> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| Source { trim: trims[i], ..Source::new(p.clone(), i as u64 + 1) })
        .collect();
    render_to_vec(&sources, None, None, EqSettings::default()).unwrap()
}

/// Length and accuracy limits per format (lossy codecs smear a little at any cut).
fn check(label: &str, files: [&str; 3], trims: [Trim; 3], max_rms: f64, max_boundary_rms: f64) {
    let parts: Vec<PathBuf> = files.iter().map(|f| fx(f)).collect();
    for (i, p) in parts.iter().enumerate() {
        let mut d = Decoder::open(p, trims[i]).unwrap();
        let pcm = d.read_all().unwrap();
        assert_eq!((pcm.len() / 2) as u64, PARTS[i], "{label} part {} decodes to the original length", i + 1);
    }
    let want = reference();
    let (got, rep) = render(&parts, trims);
    let st = compare(&got, &want, 2);
    eprintln!("{label}: len_diff={} rms={:.5} max={:.4} boundary_rms={:.5}/{:.5}", st.len_diff, st.rms, st.max_err, st.boundary_rms[0], st.boundary_rms[1]);
    assert_eq!(st.len_diff, 0, "{label}: rendered length must equal the sum of the parts");
    assert_eq!(rep.boundaries.len(), 3);
    assert_eq!(rep.boundaries[1].frame, PARTS[0], "{label}: track 2 starts at the exact frame");
    assert_eq!(rep.boundaries[2].frame, PARTS[0] + PARTS[1], "{label}: track 3 starts at the exact frame");
    assert!(st.rms <= max_rms, "{label}: overall error {} > {}", st.rms, max_rms);
    for b in st.boundary_rms {
        assert!(b <= max_boundary_rms, "{label}: boundary error {} > {}", b, max_boundary_rms);
    }
}

const NONE: [Trim; 3] = [Trim { delay: 0, padding: 0, length: 0 }; 3];

#[test]
fn gapless_wav_bit_exact() {
    check("WAV", ["part1.wav", "part2.wav", "part3.wav"], NONE, 0.0, 0.0);
}
#[test]
fn gapless_aiff_bit_exact() {
    check("AIFF", ["part1.aiff", "part2.aiff", "part3.aiff"], NONE, 0.0, 0.0);
}
#[test]
fn gapless_flac_bit_exact() {
    check("FLAC", ["part1.flac", "part2.flac", "part3.flac"], NONE, 0.0, 0.0);
}
#[test]
fn gapless_alac_bit_exact() {
    check("ALAC", ["part1-alac.m4a", "part2-alac.m4a", "part3-alac.m4a"], NONE, 0.0, 0.0);
}
#[test]
fn gapless_mp3() {
    check("MP3", ["part1.mp3", "part2.mp3", "part3.mp3"], NONE, 0.02, 0.03);
}
#[test]
fn gapless_vorbis() {
    check("Vorbis", ["part1.ogg", "part2.ogg", "part3.ogg"], NONE, 0.02, 0.03);
}
#[cfg(feature = "opus")]
#[test]
fn gapless_opus() {
    check("Opus", ["part1.opus", "part2.opus", "part3.opus"], NONE, 0.02, 0.03);
}

/// AAC in M4A: Symphonia does not trim; our MP4 reader finds the encoder delay (edit list here).
#[test]
fn gapless_aac_m4a() {
    check("AAC", ["part1-aac.m4a", "part2-aac.m4a", "part3-aac.m4a"], NONE, 0.02, 0.03);
}
