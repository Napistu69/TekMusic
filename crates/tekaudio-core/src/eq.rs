//! 10-band graphic equaliser: ten RBJ "cookbook" peaking biquads in series, plus a preamp.
//!
//! Centres 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz; gain range -12..+12 dB; Q 1.41.
//! Changes glide over about 20 ms (coefficients are interpolated) so moving a slider never clicks.
//! Bands above the Nyquist limit of the current sample rate are skipped.

use serde::{Deserialize, Serialize};

pub const EQ_BANDS_HZ: [f64; 10] = [31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
pub const EQ_LABELS: [&str; 10] = ["31", "62", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
pub const EQ_MAX_DB: f64 = 12.0;
pub const EQ_Q: f64 = 1.41;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqSettings {
    pub enabled: bool,
    pub preamp_db: f64,
    pub bands_db: [f64; 10],
    /// Lower the preamp by the largest boost so the EQ itself cannot clip.
    pub auto_preamp: bool,
    pub preset: String,
}

impl Default for EqSettings {
    fn default() -> Self {
        Self { enabled: false, preamp_db: 0.0, bands_db: [0.0; 10], auto_preamp: true, preset: "Flat".into() }
    }
}

impl EqSettings {
    pub fn normalized(mut self) -> Self {
        for b in self.bands_db.iter_mut() {
            *b = if b.is_finite() { b.clamp(-EQ_MAX_DB, EQ_MAX_DB) } else { 0.0 };
        }
        self.preamp_db = if self.preamp_db.is_finite() { self.preamp_db.clamp(-EQ_MAX_DB, EQ_MAX_DB) } else { 0.0 };
        self
    }
    /// Preamp actually applied (dB). Auto-preamp lowers it by the curve's highest point
    /// (neighbouring boosts add up, so this is measured on the real curve, not the largest slider).
    pub fn effective_preamp_db(&self) -> f64 {
        if !self.auto_preamp {
            return self.preamp_db;
        }
        let mut peak = 0.0f64;
        let rate = 48_000.0;
        let mut f = 20.0;
        while f <= 20_000.0 {
            let mut db = 0.0;
            for (i, hz) in EQ_BANDS_HZ.iter().enumerate() {
                db += Coeffs::peaking(rate, *hz, EQ_Q, self.bands_db[i]).response_db(rate, f);
            }
            peak = peak.max(db);
            f *= 2f64.powf(1.0 / 24.0);
        }
        self.preamp_db - peak
    }
    pub fn from_preset(name: &str) -> Option<Self> {
        EQ_PRESETS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(n, b)| Self {
            enabled: true,
            preamp_db: 0.0,
            bands_db: *b,
            auto_preamp: true,
            preset: n.to_string(),
        })
    }
}

/// Built-in presets (dB per band, 31 Hz .. 16 kHz).
pub const EQ_PRESETS: [(&str, [f64; 10]); 10] = [
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass Boost", [6.0, 5.0, 4.0, 2.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass Cut", [-6.0, -5.0, -3.5, -2.0, -0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Boost", [0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 2.0, 3.5, 5.0, 6.0]),
    ("Vocal", [-2.0, -2.0, -1.0, 1.0, 3.0, 3.5, 3.0, 1.5, 0.0, -1.0]),
    ("Rock", [4.5, 3.5, 2.0, -0.5, -1.5, -0.5, 1.5, 3.0, 4.0, 4.5]),
    ("Jazz", [3.0, 2.0, 1.0, 1.5, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0]),
    ("Classical", [3.0, 2.0, 1.5, 1.0, -0.5, -0.5, 0.0, 1.5, 2.5, 3.0]),
    ("Electronic", [5.0, 4.0, 1.5, 0.0, -1.5, 1.0, 0.5, 1.5, 4.0, 5.0]),
    ("Loudness", [5.0, 3.5, 0.0, 0.0, -1.0, 0.0, -0.5, 0.0, 3.5, 4.5]),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
}

impl Coeffs {
    pub const UNITY: Coeffs = Coeffs { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// RBJ Audio EQ Cookbook peaking filter (public maths).
    pub fn peaking(rate: f64, f0: f64, q: f64, gain_db: f64) -> Coeffs {
        if gain_db.abs() < 1e-6 || f0 >= rate * 0.45 {
            return Coeffs::UNITY;
        }
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * f0 / rate;
        let (sn, cs) = w0.sin_cos();
        let alpha = sn / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Coeffs {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cs) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cs) / a0,
            a2: (1.0 - alpha / a) / a0,
        }
    }

    fn lerp(&self, o: &Coeffs, t: f64) -> Coeffs {
        Coeffs {
            b0: self.b0 + (o.b0 - self.b0) * t,
            b1: self.b1 + (o.b1 - self.b1) * t,
            b2: self.b2 + (o.b2 - self.b2) * t,
            a1: self.a1 + (o.a1 - self.a1) * t,
            a2: self.a2 + (o.a2 - self.a2) * t,
        }
    }

    /// Magnitude response in dB at `f` Hz (used by the tests and the UI curve).
    pub fn response_db(&self, rate: f64, f: f64) -> f64 {
        let w = 2.0 * std::f64::consts::PI * f / rate;
        let (c1, s1) = (w.cos(), -w.sin());
        let (c2, s2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = self.b1 * s1 + self.b2 * s2;
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = self.a1 * s1 + self.a2 * s2;
        10.0 * ((nr * nr + ni * ni) / (dr * dr + di * di)).log10()
    }
}

/// The whole curve's response in dB at `f` (bands + preamp), for the UI and tests.
pub fn curve_db(settings: &EqSettings, rate: f64, f: f64) -> f64 {
    if !settings.enabled {
        return 0.0;
    }
    let mut db = settings.effective_preamp_db();
    for (i, hz) in EQ_BANDS_HZ.iter().enumerate() {
        db += Coeffs::peaking(rate, *hz, EQ_Q, settings.bands_db[i]).response_db(rate, f);
    }
    db
}

const SMOOTH_MS: f64 = 20.0;

pub struct Equalizer {
    rate: f64,
    channels: usize,
    settings: EqSettings,
    cur: [Coeffs; 10],
    target: [Coeffs; 10],
    from: [Coeffs; 10],
    /// state[channel][band] = (z1, z2), transposed direct form II.
    state: Vec<[(f64, f64); 10]>,
    preamp_cur: f64,
    preamp_target: f64,
    preamp_from: f64,
    ramp_len: usize,
    ramp_pos: usize,
    active: bool,
}

impl Equalizer {
    pub fn new(rate: u32, channels: usize, settings: EqSettings) -> Self {
        let mut e = Self {
            rate: rate as f64,
            channels: channels.max(1),
            settings: EqSettings::default(),
            cur: [Coeffs::UNITY; 10],
            target: [Coeffs::UNITY; 10],
            from: [Coeffs::UNITY; 10],
            state: vec![[(0.0, 0.0); 10]; channels.max(1)],
            preamp_cur: 1.0,
            preamp_target: 1.0,
            preamp_from: 1.0,
            ramp_len: ((rate as f64) * SMOOTH_MS / 1000.0) as usize,
            ramp_pos: 0,
            active: false,
        };
        e.set(settings, false);
        e
    }

    pub fn settings(&self) -> &EqSettings {
        &self.settings
    }

    /// New settings. `smooth` glides over ~20 ms; false jumps (start of playback, tests).
    pub fn set(&mut self, settings: EqSettings, smooth: bool) {
        let settings = settings.normalized();
        let mut target = [Coeffs::UNITY; 10];
        let mut pre = 1.0;
        if settings.enabled {
            for (i, hz) in EQ_BANDS_HZ.iter().enumerate() {
                target[i] = Coeffs::peaking(self.rate, *hz, EQ_Q, settings.bands_db[i]);
            }
            pre = 10f64.powf(settings.effective_preamp_db() / 20.0);
        }
        self.settings = settings;
        self.target = target;
        self.preamp_target = pre;
        if smooth && self.ramp_len > 0 {
            self.from = self.cur;
            self.preamp_from = self.preamp_cur;
            self.ramp_pos = 0;
        } else {
            self.cur = target;
            self.preamp_cur = pre;
            self.ramp_pos = self.ramp_len;
        }
        self.active = self.settings.enabled || self.cur.iter().any(|c| *c != Coeffs::UNITY) || self.ramp_pos < self.ramp_len;
    }

    pub fn reset(&mut self) {
        for s in self.state.iter_mut() {
            *s = [(0.0, 0.0); 10];
        }
    }

    /// Processes interleaved samples in place.
    pub fn process(&mut self, buf: &mut [f32]) {
        if !self.active {
            return;
        }
        let ch = self.channels;
        let frames = buf.len() / ch;
        let mut f = 0;
        while f < frames {
            // Advance the glide in blocks of 32 frames.
            let block = 32.min(frames - f);
            if self.ramp_pos < self.ramp_len {
                self.ramp_pos = (self.ramp_pos + block).min(self.ramp_len);
                let t = self.ramp_pos as f64 / self.ramp_len as f64;
                for i in 0..10 {
                    self.cur[i] = self.from[i].lerp(&self.target[i], t);
                }
                self.preamp_cur = self.preamp_from + (self.preamp_target - self.preamp_from) * t;
            }
            let pre = self.preamp_cur;
            for fr in f..f + block {
                for c in 0..ch {
                    let idx = fr * ch + c;
                    let mut x = buf[idx] as f64 * pre;
                    let st = &mut self.state[c];
                    for (b, k) in self.cur.iter().enumerate() {
                        if *k == Coeffs::UNITY {
                            continue;
                        }
                        let (z1, z2) = st[b];
                        let y = k.b0 * x + z1;
                        st[b] = (k.b1 * x - k.a1 * y + z2, k.b2 * x - k.a2 * y);
                        x = y;
                    }
                    buf[idx] = x as f32;
                }
            }
            f += block;
        }
        if self.ramp_pos >= self.ramp_len && !self.settings.enabled && self.cur.iter().all(|c| *c == Coeffs::UNITY) {
            self.active = false;
            self.reset();
        }
    }
}
