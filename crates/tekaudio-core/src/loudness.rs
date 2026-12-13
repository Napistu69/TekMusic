//! ReplayGain 2.0 and EBU R128 loudness.
//!
//! Scan: integrated loudness (BS.1770 / EBU R128 via the `ebur128` crate) and true peak.
//! ReplayGain 2.0 gain = -18 LUFS - measured loudness. Album gain uses all tracks together.
//! Playback: Off / Track / Album / Auto (album gain while consecutive tracks of one album play),
//! a preamp, a separate preamp for untagged files, and clip prevention (gain x peak <= 1.0).
//! Opus R128_TRACK_GAIN / R128_ALBUM_GAIN are Q7.8 numbers relative to -23 LUFS; we add 5 dB to
//! bring them to the -18 LUFS ReplayGain reference (RFC 7845 for the format).

use ebur128::{EbuR128, Mode};
use serde::{Deserialize, Serialize};

use crate::decode::{DecodeError, Decoder, Trim};

pub const RG_REFERENCE_LUFS: f64 = -18.0;
pub const OPUS_R128_OFFSET_DB: f64 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum RgMode {
    Off,
    Track,
    Album,
    #[default]
    Auto,
}

impl RgMode {
    pub fn parse(s: &str) -> Option<RgMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(RgMode::Off),
            "track" => Some(RgMode::Track),
            "album" => Some(RgMode::Album),
            "auto" => Some(RgMode::Auto),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RgSettings {
    pub mode: RgMode,
    /// Added to every tagged gain (dB).
    pub preamp_db: f64,
    /// Used when a file has no gain at all (dB).
    pub untagged_db: f64,
    pub prevent_clipping: bool,
}

impl Default for RgSettings {
    fn default() -> Self {
        Self { mode: RgMode::Auto, preamp_db: 0.0, untagged_db: 0.0, prevent_clipping: true }
    }
}

/// What we know about one track's loudness (dB gains, linear peaks).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GainInfo {
    pub track_gain: Option<f64>,
    pub track_peak: Option<f64>,
    pub album_gain: Option<f64>,
    pub album_peak: Option<f64>,
}

/// Opus R128 tag value (Q7.8 integer, relative to -23 LUFS) to a ReplayGain dB value.
pub fn r128_to_replaygain_db(q78: i32) -> f64 {
    q78 as f64 / 256.0 + OPUS_R128_OFFSET_DB
}

/// Parses "-3.20 dB" / "+1.5" / "-3,20 dB".
pub fn parse_gain_db(s: &str) -> Option<f64> {
    let t = s.trim().trim_end_matches(|c: char| c.is_alphabetic() || c.is_whitespace()).replace(',', ".");
    t.trim().parse::<f64>().ok().filter(|v| v.is_finite() && v.abs() < 64.0)
}

pub fn parse_peak(s: &str) -> Option<f64> {
    s.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0 && *v < 100.0)
}

pub fn format_gain(db: f64) -> String {
    format!("{db:+.2} dB")
}
pub fn format_peak(p: f64) -> String {
    format!("{p:.6}")
}

/// The gain to apply (dB) for one track. `album_context` is true when Auto should use album gain
/// (the previous or next queued track is from the same album).
pub fn resolve_gain_db(s: &RgSettings, info: &GainInfo, album_context: bool) -> f64 {
    let use_album = match s.mode {
        RgMode::Off => return 0.0,
        RgMode::Track => false,
        RgMode::Album => true,
        RgMode::Auto => album_context,
    };
    let (gain, peak) = if use_album {
        (info.album_gain.or(info.track_gain), info.album_peak.or(info.track_peak))
    } else {
        (info.track_gain.or(info.album_gain), info.track_peak.or(info.album_peak))
    };
    let Some(g) = gain else { return s.untagged_db };
    let mut db = g + s.preamp_db;
    if s.prevent_clipping {
        if let Some(p) = peak.filter(|p| *p > 0.0) {
            let max_db = -20.0 * p.log10();
            db = db.min(max_db);
        }
    }
    db
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoudnessResult {
    pub integrated_lufs: f64,
    pub true_peak: f64,
    pub gain_db: f64,
    pub frames: u64,
}

/// One running measurement (one track).
pub struct Meter {
    ebu: EbuR128,
    channels: u32,
    frames: u64,
}

impl Meter {
    pub fn new(channels: u32, rate: u32) -> Result<Self, String> {
        let ebu = EbuR128::new(channels, rate, Mode::I | Mode::TRUE_PEAK).map_err(|e| format!("{e:?}"))?;
        Ok(Self { ebu, channels, frames: 0 })
    }
    pub fn add(&mut self, interleaved: &[f32]) -> Result<(), String> {
        self.frames += (interleaved.len() / self.channels as usize) as u64;
        self.ebu.add_frames_f32(interleaved).map_err(|e| format!("{e:?}"))
    }
    pub fn result(&self) -> Result<LoudnessResult, String> {
        let lufs = self.ebu.loudness_global().map_err(|e| format!("{e:?}"))?;
        let mut peak = 0f64;
        for c in 0..self.channels {
            peak = peak.max(self.ebu.true_peak(c).map_err(|e| format!("{e:?}"))?);
        }
        // Digital silence has no loudness (-inf); give it no gain.
        let gain = if lufs.is_finite() { RG_REFERENCE_LUFS - lufs } else { 0.0 };
        Ok(LoudnessResult { integrated_lufs: lufs, true_peak: peak, gain_db: gain, frames: self.frames })
    }
}

/// Album loudness: all tracks gated together (EBU R128 "loudness_global_multiple").
pub fn album_result(meters: &[Meter]) -> Result<LoudnessResult, String> {
    let lufs = EbuR128::loudness_global_multiple(meters.iter().map(|m| &m.ebu)).map_err(|e| format!("{e:?}"))?;
    let mut peak = 0f64;
    let mut frames = 0;
    for m in meters {
        peak = peak.max(m.result()?.true_peak);
        frames += m.frames;
    }
    let gain = if lufs.is_finite() { RG_REFERENCE_LUFS - lufs } else { 0.0 };
    Ok(LoudnessResult { integrated_lufs: lufs, true_peak: peak, gain_db: gain, frames })
}

/// Decodes a whole file and measures it. Returns the meter so album gain can be computed after.
pub fn scan_file(path: &std::path::Path, trim: Trim) -> Result<(LoudnessResult, Meter), DecodeError> {
    let mut dec = Decoder::open(path, trim)?;
    let ch = dec.channels().max(1);
    let mut meter = Meter::new(ch as u32, dec.info.sample_rate).map_err(DecodeError::Decode)?;
    let mut buf = vec![0f32; 8192 * ch];
    loop {
        let n = dec.read(&mut buf)?;
        if n == 0 {
            break;
        }
        meter.add(&buf[..n * ch]).map_err(DecodeError::Decode)?;
    }
    let r = meter.result().map_err(DecodeError::Decode)?;
    Ok((r, meter))
}
