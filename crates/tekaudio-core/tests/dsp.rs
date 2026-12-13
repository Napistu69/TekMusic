//! EQ, ReplayGain/loudness, resampler and real-time player tests (all offline, no sound card).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tekaudio_core::eq::{curve_db, EqSettings, Equalizer, EQ_BANDS_HZ, EQ_PRESETS};
use tekaudio_core::loudness::{self, GainInfo, RgMode, RgSettings};
use tekaudio_core::pipeline::{render_to_vec, Source};
use tekaudio_core::player::{Player, PlayerEvent};
use tekaudio_core::resample::StreamResampler;
use tekaudio_core::wav::{write_wav, WavFormat};

fn fx(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn sine(rate: u32, hz: f64, amp: f64, secs: f64, ch: usize) -> Vec<f32> {
    let n = (rate as f64 * secs) as usize;
    let mut v = Vec::with_capacity(n * ch);
    for i in 0..n {
        let s = (amp * (2.0 * std::f64::consts::PI * hz * i as f64 / rate as f64).sin()) as f32;
        for _ in 0..ch {
            v.push(s);
        }
    }
    v
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Gain (dB) the EQ applies to a steady sine at `hz`, measured after the filter settles.
fn measure_gain_db(eq: &EqSettings, rate: u32, hz: f64) -> f64 {
    let mut e = Equalizer::new(rate, 1, eq.clone());
    let secs = (40.0 / hz).max(0.25) + 0.25;
    let mut x = sine(rate, hz, 0.1, secs, 1);
    let input_rms = rms(&x[x.len() / 2..]);
    e.process(&mut x);
    let out = &x[x.len() / 2..];
    20.0 * (rms(out) / input_rms).log10()
}

#[test]
fn eq_each_band_hits_its_gain_at_its_centre_within_half_a_db() {
    for rate in [44_100u32, 48_000] {
        for (i, hz) in EQ_BANDS_HZ.iter().enumerate() {
            if *hz >= rate as f64 * 0.45 {
                continue;
            }
            for gain in [-12.0, -6.0, 6.0, 12.0] {
                let mut s = EqSettings { enabled: true, auto_preamp: false, ..Default::default() };
                s.bands_db[i] = gain;
                let got = measure_gain_db(&s, rate, *hz);
                assert!((got - gain).abs() <= 0.5, "{rate} Hz rate, band {hz} Hz set {gain} dB, measured {got:.3} dB");
            }
        }
    }
}

#[test]
fn eq_frequency_sweep_matches_the_curve_for_every_preset() {
    let rate = 48_000;
    // 1/3-octave sweep, 25 Hz .. 16 kHz.
    let freqs: Vec<f64> = (0..29).map(|k| 25.0 * 2f64.powf(k as f64 / 3.0)).filter(|f| *f < 17_000.0).collect();
    for (name, _) in EQ_PRESETS.iter() {
        let s = EqSettings::from_preset(name).unwrap();
        for f in &freqs {
            let want = curve_db(&s, rate as f64, *f);
            let got = measure_gain_db(&s, rate, *f);
            assert!((got - want).abs() <= 0.5, "preset {name} at {f:.0} Hz: target {want:.2} dB, measured {got:.2} dB");
        }
    }
}

#[test]
fn eq_bypass_is_bit_exact_and_auto_preamp_prevents_boost() {
    let x = sine(48_000, 440.0, 0.3, 0.2, 2);
    let mut y = x.clone();
    let mut e = Equalizer::new(48_000, 2, EqSettings::default());
    e.process(&mut y);
    assert_eq!(x, y, "disabled EQ must not touch the samples");
    let s = EqSettings::from_preset("Bass Boost").unwrap();
    assert!(s.effective_preamp_db() <= -6.0, "auto-preamp at least cancels the biggest slider");
    let peak = (20..20_000).step_by(10).map(|f| curve_db(&s, 48_000.0, f as f64)).fold(f64::MIN, f64::max);
    assert!(peak <= 0.05, "auto-preamp keeps the curve at or below ~0 dB, got {peak}");
}

#[test]
fn eq_through_the_offline_null_sink() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("tone.wav");
    write_wav(&p, 48_000, 2, &sine(48_000, 1000.0, 0.1, 1.0, 2), WavFormat::F32).unwrap();
    let mut s = EqSettings { enabled: true, auto_preamp: false, ..Default::default() };
    s.bands_db[5] = 6.0; // 1 kHz
    let (out, _) = render_to_vec(&[Source::new(&p, 1)], None, None, s).unwrap();
    let g = 20.0 * (rms(&out[out.len() / 2..]) / (0.1 / 2f64.sqrt())).log10();
    assert!((g - 6.0).abs() <= 0.5, "1 kHz +6 dB through the pipeline measured {g:.3} dB");
}

#[test]
fn ebu_r128_reference_sine_is_minus_23_lufs() {
    // EBU Tech 3341 case: stereo 1 kHz sine at -23 dBFS reads -23.0 LUFS (+-0.1).
    let amp = 10f64.powf(-23.0 / 20.0);
    let x = sine(48_000, 1000.0, amp, 20.0, 2);
    let mut m = loudness::Meter::new(2, 48_000).unwrap();
    m.add(&x).unwrap();
    let r = m.result().unwrap();
    assert!((r.integrated_lufs + 23.0).abs() <= 0.1, "measured {} LUFS", r.integrated_lufs);
    assert!((r.gain_db - 5.0).abs() <= 0.1, "ReplayGain 2.0 gain = -18 - (-23) = +5 dB, got {}", r.gain_db);
    assert!((r.true_peak - amp).abs() < 0.01, "true peak {}", r.true_peak);
}

#[test]
fn replaygain_scan_of_a_file_and_album_gain() {
    let dir = tempfile::tempdir().unwrap();
    let quiet = dir.path().join("quiet.wav");
    let loud = dir.path().join("loud.wav");
    write_wav(&quiet, 48_000, 2, &sine(48_000, 1000.0, 10f64.powf(-26.0 / 20.0), 10.0, 2), WavFormat::F32).unwrap();
    write_wav(&loud, 48_000, 2, &sine(48_000, 1000.0, 10f64.powf(-14.0 / 20.0), 10.0, 2), WavFormat::F32).unwrap();
    let (rq, mq) = loudness::scan_file(&quiet, Default::default()).unwrap();
    let (rl, ml) = loudness::scan_file(&loud, Default::default()).unwrap();
    assert!((rq.gain_db - 8.0).abs() < 0.15, "quiet track gain {}", rq.gain_db);
    assert!((rl.gain_db + 4.0).abs() < 0.15, "loud track gain {}", rl.gain_db);
    let album = loudness::album_result(&[mq, ml]).unwrap();
    assert!(album.gain_db < rq.gain_db && album.gain_db > rl.gain_db, "album gain {} between the tracks", album.gain_db);
    assert!((album.true_peak - rl.true_peak).abs() < 1e-9, "album peak is the loudest track's peak");
}

#[test]
fn replaygain_modes_preamp_clip_prevention_and_opus_r128() {
    let info = GainInfo { track_gain: Some(-3.0), track_peak: Some(0.5), album_gain: Some(-5.0), album_peak: Some(0.9) };
    let mut s = RgSettings { mode: RgMode::Track, preamp_db: 0.0, untagged_db: -2.0, prevent_clipping: true };
    assert_eq!(loudness::resolve_gain_db(&s, &info, true), -3.0);
    s.mode = RgMode::Album;
    assert_eq!(loudness::resolve_gain_db(&s, &info, false), -5.0);
    s.mode = RgMode::Auto;
    assert_eq!(loudness::resolve_gain_db(&s, &info, true), -5.0, "auto uses album gain inside an album run");
    assert_eq!(loudness::resolve_gain_db(&s, &info, false), -3.0, "auto uses track gain for a mixed queue");
    s.mode = RgMode::Off;
    assert_eq!(loudness::resolve_gain_db(&s, &info, true), 0.0);
    s.mode = RgMode::Track;
    assert_eq!(loudness::resolve_gain_db(&s, &GainInfo::default(), false), -2.0, "untagged files get the untagged preamp");
    // Clip prevention: +10 dB on a 0.5 peak would clip; it is held to +6.02 dB (0.5 * 2.0 = 1.0).
    let hot = GainInfo { track_gain: Some(10.0), track_peak: Some(0.5), ..Default::default() };
    let g = loudness::resolve_gain_db(&s, &hot, false);
    assert!((g - 6.0206).abs() < 0.01, "clip-prevented gain {g}");
    s.prevent_clipping = false;
    assert_eq!(loudness::resolve_gain_db(&s, &hot, false), 10.0);
    s.preamp_db = 2.0;
    assert_eq!(loudness::resolve_gain_db(&s, &info, false), -1.0);
    // Opus R128_TRACK_GAIN is Q7.8 against -23 LUFS: -1280/256 = -5 dB, +5 dB offset -> 0 dB.
    assert_eq!(loudness::r128_to_replaygain_db(-1280), 0.0);
    assert_eq!(loudness::r128_to_replaygain_db(256), 6.0);
    assert_eq!(loudness::parse_gain_db("-3.20 dB"), Some(-3.2));
    assert_eq!(loudness::parse_gain_db("+1,5 dB"), Some(1.5));
    assert_eq!(loudness::parse_peak("0.987654"), Some(0.987654));
    assert_eq!(loudness::format_gain(-3.2), "-3.20 dB");
}

#[test]
fn replaygain_is_applied_in_the_pipeline() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.wav");
    write_wav(&p, 48_000, 2, &sine(48_000, 1000.0, 0.2, 0.5, 2), WavFormat::F32).unwrap();
    let src = Source { gain_db: -6.0206, ..Source::new(&p, 1) };
    let (out, _) = render_to_vec(&[src], None, None, EqSettings::default()).unwrap();
    let peak = out.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!((peak - 0.1).abs() < 0.002, "-6 dB halves the level, peak {peak}");
}

#[test]
fn resampler_keeps_exact_length_and_pitch() {
    for (from, to) in [(44_100u32, 48_000u32), (48_000, 44_100), (96_000, 48_000)] {
        let x = sine(from, 1000.0, 0.5, 1.0, 2);
        let mut r = StreamResampler::new(from, to, 2).unwrap();
        let mut out = Vec::new();
        for chunk in x.chunks(2 * 777) {
            r.push(chunk, &mut out).unwrap();
        }
        r.finish(&mut out).unwrap();
        assert_eq!(out.len() / 2, to as usize, "{from} -> {to}: one second stays one second");
        // Pitch: count rising zero crossings of the left channel in the middle.
        let left: Vec<f32> = out.iter().step_by(2).cloned().collect();
        let mid = &left[to as usize / 4..to as usize * 3 / 4];
        let zc = mid.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        assert!((499..=501).contains(&zc), "{from} -> {to}: 1 kHz stays 1 kHz ({zc} cycles in 0.5 s)");
    }
}

#[test]
fn gapless_render_to_another_rate_keeps_length() {
    let parts = [fx("part1.flac"), fx("part2.flac"), fx("part3.flac")];
    let sources: Vec<Source> = parts.iter().enumerate().map(|(i, p)| Source::new(p, i as u64)).collect();
    let (out, rep) = render_to_vec(&sources, Some(44_100), Some(2), EqSettings::default()).unwrap();
    let want: u64 = [12011u64, 11987, 12002].iter().map(|n| (n * 44_100).div_ceil(48_000)).sum();
    assert_eq!(rep.frames, want);
    assert_eq!(out.len() as u64 / 2, want);
}

#[test]
fn player_plays_a_gapless_queue_on_the_null_output() {
    let player = Player::new(EqSettings::default(), true);
    let srcs: Vec<Source> = ["part1.wav", "part2.wav", "part3.wav"].iter().enumerate().map(|(i, f)| Source::new(fx(f), i as u64 + 1)).collect();
    player.set_volume(1.0);
    player.load(srcs, true);
    let t = Instant::now();
    let mut started = Vec::new();
    let mut ended = false;
    while t.elapsed() < Duration::from_secs(5) && !ended {
        for e in player.poll_events() {
            match e {
                PlayerEvent::TrackStarted { token } => started.push(token),
                PlayerEvent::QueueEnded => ended = true,
                PlayerEvent::Error { message, .. } => panic!("player error: {message}"),
                PlayerEvent::DeviceChanged { .. } => {}
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(started, vec![1, 2, 3], "track-started events in order");
    assert!(ended, "queue end reported");
    let el = t.elapsed().as_secs_f64();
    assert!(el >= 0.7, "played at real-time speed ({el:.2} s for 0.75 s of audio)");
    let st = player.status();
    assert!(!st.playing);
    assert_eq!(st.backend, "null");
}

#[test]
fn player_seek_pause_and_resume_position() {
    let player = Player::new(EqSettings::default(), true);
    player.load(vec![Source::new(fx("reference.wav"), 7)], false);
    std::thread::sleep(Duration::from_millis(150));
    player.seek_ms(500);
    player.play();
    let t = Instant::now();
    let mut seen = None;
    while t.elapsed() < Duration::from_secs(2) {
        let s = player.status();
        if s.token == Some(7) && s.position_ms >= 500 {
            seen = Some(s.position_ms);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let pos = seen.expect("position reported after seek");
    assert!((500..620).contains(&pos), "position after seek {pos}");
    player.pause();
    std::thread::sleep(Duration::from_millis(150));
    let a = player.status().position_ms;
    std::thread::sleep(Duration::from_millis(150));
    let b = player.status().position_ms;
    assert!(b.abs_diff(a) <= 15, "paused position holds still ({a} -> {b})");
    assert_eq!(player.status().duration_ms, Some(750));
}

#[test]
fn opening_a_missing_file_reports_an_error_and_moves_on() {
    let srcs = vec![Source::new("/nonexistent/x.flac", 1), Source::new(fx("part1.wav"), 2)];
    let (out, rep) = render_to_vec(&srcs[1..], None, None, EqSettings::default()).unwrap();
    assert_eq!(out.len() / 2, 12011);
    assert!(rep.errors.is_empty());
    let mut p = tekaudio_core::pipeline::Pipeline::new(48_000, 2, EqSettings::default());
    for s in srcs {
        p.push(s);
    }
    let mut buf = vec![0f32; 4096];
    let mut n = 0;
    loop {
        let k = p.render(&mut buf);
        if k == 0 {
            break;
        }
        n += k;
    }
    assert_eq!(n, 12011);
    let errs = p.take_errors();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].token, 1);
}

#[test]
fn device_probe_never_panics() {
    let p = tekaudio_core::output::probe_devices();
    assert!(!p.note.is_empty());
}
