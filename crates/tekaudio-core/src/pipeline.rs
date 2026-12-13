//! The gapless render pipeline, shared by real playback and the offline null-sink renderer.
//!
//! Sources are decoded one after another into the same output stream with no flush between them,
//! so the listener (or the WAV file) never sees a boundary. The next source is opened ("preloaded")
//! a few seconds before the current one ends. Each source start is reported as a `Boundary` at the
//! exact output frame, which is how "track changed" events line up with the audio.
//!
//! Per source: decode -> gapless trim -> channel map -> resample -> ReplayGain.
//! Then for the whole stream: 10-band EQ -> soft safety limiter.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};

use crate::decode::{DecodeError, Decoder, Trim};
use crate::eq::{EqSettings, Equalizer};
use crate::resample::StreamResampler;
use crate::wav::{write_wav, WavFormat};

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub path: PathBuf,
    /// Caller's id (TekMusic uses the queue entry id).
    pub token: u64,
    pub trim: Trim,
    /// ReplayGain to apply, dB (already resolved for the mode).
    pub gain_db: f64,
    /// Start this far in (resume / seek-on-load), in the source's own frames.
    pub start_frame: u64,
}

impl Source {
    pub fn new(path: impl Into<PathBuf>, token: u64) -> Self {
        Self { path: path.into(), token, trim: Trim::default(), gain_db: 0.0, start_frame: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Boundary {
    /// Output frame where this source's first sample lands.
    pub frame: u64,
    pub token: u64,
    /// Source frame the source started at (resume), for position maths.
    pub start_frame: u64,
    pub source_rate: u32,
    /// Output frames this source will last, if known.
    pub frames: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SourceError {
    pub token: u64,
    pub path: String,
    pub message: String,
}

struct Active {
    src: Source,
    dec: Decoder,
    rs: Option<StreamResampler>,
    in_ch: usize,
    gain: f32,
    buf: Vec<f32>,
    pos: usize,
    eof: bool,
    decode_buf: Vec<f32>,
    mapped: Vec<f32>,
    /// Output frames this source will produce (after trim/resample), if known.
    out_total: Option<u64>,
    out_done: u64,
}

const DECODE_FRAMES: usize = 2048;

impl Active {
    fn open(src: Source, out_rate: u32) -> Result<Self, DecodeError> {
        let mut dec = Decoder::open(&src.path, src.trim)?;
        if src.start_frame > 0 {
            dec.seek(src.start_frame)?;
        }
        let in_ch = dec.channels().max(1);
        let rate = dec.info.sample_rate;
        let rs: Option<StreamResampler> = None;
        let out_total = dec.info.frames.map(|f| {
            let rem = f.saturating_sub(src.start_frame);
            (rem as u128 * out_rate as u128).div_ceil(rate as u128) as u64
        });
        let gain = 10f64.powf(src.gain_db / 20.0) as f32;
        Ok(Self { src, dec, rs, in_ch, gain, buf: Vec::new(), pos: 0, eof: false, decode_buf: Vec::new(), mapped: Vec::new(), out_total, out_done: 0 })
    }

    /// Decodes one block into `buf` (output channels and rate). False when nothing more will come.
    fn fill(&mut self, out_rate: u32, out_ch: usize) -> Result<bool, DecodeError> {
        if self.eof {
            return Ok(false);
        }
        self.in_ch = self.dec.channels().max(1);
        let in_ch = self.in_ch;
        self.decode_buf.resize(DECODE_FRAMES * in_ch, 0.0);
        let n = self.dec.read(&mut self.decode_buf)?;
        self.buf.clear();
        self.pos = 0;
        self.mapped.clear();
        map_channels(&self.decode_buf[..n * in_ch], in_ch, out_ch, &mut self.mapped);
        let rate = self.dec.info.sample_rate;
        if rate != out_rate && self.rs.is_none() {
            self.rs = Some(StreamResampler::new(rate, out_rate, out_ch).map_err(DecodeError::Decode)?);
        }
        if let Some(rs) = self.rs.as_mut() {
            if rs.rates().0 != rate {
                *rs = StreamResampler::new(rate, out_rate, out_ch).map_err(DecodeError::Decode)?;
            }
            rs.push(&self.mapped, &mut self.buf).map_err(DecodeError::Decode)?;
            if n == 0 {
                rs.finish(&mut self.buf).map_err(DecodeError::Decode)?;
            }
        } else {
            std::mem::swap(&mut self.buf, &mut self.mapped);
        }
        if (self.gain - 1.0).abs() > 1e-7 {
            for s in self.buf.iter_mut() {
                *s *= self.gain;
            }
        }
        if n == 0 {
            self.eof = true;
        }
        Ok(!self.buf.is_empty() || !self.eof)
    }

    fn remaining_out_frames(&self) -> Option<u64> {
        self.out_total.map(|t| t.saturating_sub(self.out_done))
    }
}

/// Mono -> both sides; more channels than outputs -> averaged into the outputs.
pub fn map_channels(input: &[f32], in_ch: usize, out_ch: usize, out: &mut Vec<f32>) {
    if in_ch == out_ch {
        out.extend_from_slice(input);
        return;
    }
    let frames = input.len() / in_ch;
    out.reserve(frames * out_ch);
    for f in 0..frames {
        let fr = &input[f * in_ch..(f + 1) * in_ch];
        for c in 0..out_ch {
            if in_ch < out_ch {
                out.push(fr[c % in_ch]);
            } else {
                let (mut sum, mut n) = (0f32, 0f32);
                let mut i = c;
                while i < in_ch {
                    sum += fr[i];
                    n += 1.0;
                    i += out_ch;
                }
                out.push(if n > 0.0 { sum / n } else { 0.0 });
            }
        }
    }
}

/// Transparent below 0.95 full scale; above it, a smooth curve that never passes 1.0.
#[inline]
pub fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.95 {
        x
    } else {
        x.signum() * (0.95 + 0.05 * ((a - 0.95) / 0.05).tanh())
    }
}

pub struct Pipeline {
    out_rate: u32,
    out_ch: usize,
    queue: VecDeque<Source>,
    current: Option<Active>,
    next: Option<Active>,
    eq: Equalizer,
    produced: u64,
    boundaries: Vec<Boundary>,
    errors: Vec<SourceError>,
    preload_frames: u64,
    fade_in_left: usize,
    fade_len: usize,
    pub limiter: bool,
}

impl Pipeline {
    pub fn new(out_rate: u32, out_ch: usize, eq: EqSettings) -> Self {
        Self {
            out_rate,
            out_ch: out_ch.max(1),
            queue: VecDeque::new(),
            current: None,
            next: None,
            eq: Equalizer::new(out_rate, out_ch.max(1), eq),
            produced: 0,
            boundaries: Vec::new(),
            errors: Vec::new(),
            preload_frames: out_rate as u64 * 5,
            fade_in_left: 0,
            fade_len: (out_rate as usize * 5 / 1000).max(1),
            limiter: true,
        }
    }

    pub fn out_rate(&self) -> u32 {
        self.out_rate
    }
    pub fn out_channels(&self) -> usize {
        self.out_ch
    }
    pub fn produced_frames(&self) -> u64 {
        self.produced
    }
    pub fn set_eq(&mut self, s: EqSettings) {
        self.eq.set(s, true);
    }
    pub fn eq_settings(&self) -> &EqSettings {
        self.eq.settings()
    }
    pub fn push(&mut self, s: Source) {
        self.queue.push_back(s);
    }
    /// Drops queued (not yet started) sources, including a preloaded one.
    pub fn clear_upcoming(&mut self) {
        self.queue.clear();
        self.next = None;
    }
    /// Drops everything and restarts the output frame counter (new playback).
    pub fn clear_all(&mut self) {
        self.clear_upcoming();
        self.current = None;
        self.produced = 0;
        self.eq.reset();
        self.boundaries.clear();
    }
    pub fn current_token(&self) -> Option<u64> {
        self.current.as_ref().map(|a| a.src.token)
    }
    pub fn upcoming_tokens(&self) -> Vec<u64> {
        self.next.iter().map(|a| a.src.token).chain(self.queue.iter().map(|s| s.token)).collect()
    }
    pub fn is_idle(&self) -> bool {
        self.current.is_none() && self.next.is_none() && self.queue.is_empty()
    }
    pub fn take_boundaries(&mut self) -> Vec<Boundary> {
        std::mem::take(&mut self.boundaries)
    }
    pub fn take_errors(&mut self) -> Vec<SourceError> {
        std::mem::take(&mut self.errors)
    }

    fn open(&mut self, s: Source) -> Option<Active> {
        match Active::open(s.clone(), self.out_rate) {
            Ok(a) => Some(a),
            Err(e) => {
                self.errors.push(SourceError { token: s.token, path: s.path.display().to_string(), message: e.to_string() });
                None
            }
        }
    }

    fn start_next(&mut self, at: u64) -> bool {
        let a = match self.next.take() {
            Some(a) => Some(a),
            None => {
                let mut opened = None;
                while let Some(s) = self.queue.pop_front() {
                    if let Some(a) = self.open(s) {
                        opened = Some(a);
                        break;
                    }
                }
                opened
            }
        };
        match a {
            Some(a) => {
                self.boundaries.push(Boundary {
                    frame: at,
                    token: a.src.token,
                    start_frame: a.src.start_frame,
                    source_rate: a.dec.info.sample_rate,
                    frames: a.out_total,
                });
                self.current = Some(a);
                true
            }
            None => false,
        }
    }

    fn maybe_preload(&mut self) {
        if self.next.is_some() || self.queue.is_empty() {
            return;
        }
        let near_end = match self.current.as_ref() {
            Some(a) => a.eof || a.remaining_out_frames().is_none_or(|r| r <= self.preload_frames),
            None => true,
        };
        if near_end {
            while let Some(s) = self.queue.pop_front() {
                if let Some(a) = self.open(s) {
                    self.next = Some(a);
                    break;
                }
            }
        }
    }

    /// Renders up to out.len()/channels frames. Returns frames written; 0 = nothing left to play.
    pub fn render(&mut self, out: &mut [f32]) -> usize {
        let ch = self.out_ch;
        let want = out.len() / ch;
        let mut got = 0;
        while got < want {
            if self.current.is_none() && !self.start_next(self.produced + got as u64) {
                break;
            }
            self.maybe_preload();
            let cur = self.current.as_mut().unwrap();
            if cur.pos >= cur.buf.len() {
                match cur.fill(self.out_rate, ch) {
                    Ok(true) => continue,
                    Ok(false) => {
                        self.current = None;
                        continue;
                    }
                    Err(e) => {
                        self.errors.push(SourceError { token: cur.src.token, path: cur.src.path.display().to_string(), message: e.to_string() });
                        self.current = None;
                        continue;
                    }
                }
            }
            let avail = (cur.buf.len() - cur.pos) / ch;
            let n = avail.min(want - got);
            out[got * ch..(got + n) * ch].copy_from_slice(&cur.buf[cur.pos..cur.pos + n * ch]);
            cur.pos += n * ch;
            cur.out_done += n as u64;
            got += n;
        }
        let block = &mut out[..got * ch];
        self.eq.process(block);
        if self.fade_in_left > 0 {
            for f in 0..got {
                if self.fade_in_left == 0 {
                    break;
                }
                let g = 1.0 - self.fade_in_left as f32 / self.fade_len as f32;
                for c in 0..ch {
                    block[f * ch + c] *= g;
                }
                self.fade_in_left -= 1;
            }
        }
        if self.limiter {
            for s in block.iter_mut() {
                *s = soft_limit(*s);
            }
        }
        self.produced += got as u64;
        got
    }

    /// Seeks the current source (frames in the source's own rate). Fades in over 5 ms.
    pub fn seek_current(&mut self, source_frame: u64) -> Result<(), DecodeError> {
        let rate = self.out_rate;
        let Some(cur) = self.current.as_mut() else { return Ok(()) };
        let reached = cur.dec.seek(source_frame)?;
        cur.buf.clear();
        cur.pos = 0;
        cur.eof = false;
        if let Some(rs) = cur.rs.as_mut() {
            rs.reset();
        }
        cur.src.start_frame = reached;
        let src_rate = cur.dec.info.sample_rate;
        cur.out_total = cur.dec.info.frames.map(|f| (f.saturating_sub(reached) as u128 * rate as u128).div_ceil(src_rate as u128) as u64);
        cur.out_done = 0;
        self.eq.reset();
        self.fade_in_left = self.fade_len;
        self.boundaries.push(Boundary { frame: self.produced, token: cur.src.token, start_frame: reached, source_rate: src_rate, frames: cur.out_total });
        Ok(())
    }

    pub fn fade_in(&mut self) {
        self.fade_in_left = self.fade_len;
    }
}

/// Result of an offline render.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RenderReport {
    pub frames: u64,
    pub rate: u32,
    pub channels: usize,
    pub boundaries: Vec<Boundary>,
    pub errors: Vec<SourceError>,
}

/// The null sink: renders a whole queue (gapless) into memory, no sound card needed.
pub fn render_to_vec(sources: &[Source], out_rate: Option<u32>, out_ch: Option<usize>, eq: EqSettings) -> Result<(Vec<f32>, RenderReport), DecodeError> {
    let first = sources.first().ok_or_else(|| DecodeError::Io("nothing to render".into()))?;
    let info = Decoder::open(&first.path, first.trim)?.info;
    let rate = out_rate.unwrap_or(info.sample_rate);
    let ch = out_ch.unwrap_or(info.channels as usize).max(1);
    let mut p = Pipeline::new(rate, ch, eq);
    for s in sources {
        p.push(s.clone());
    }
    let mut all = Vec::new();
    let mut buf = vec![0f32; 4096 * ch];
    loop {
        let n = p.render(&mut buf);
        if n == 0 {
            break;
        }
        all.extend_from_slice(&buf[..n * ch]);
    }
    let report = RenderReport { frames: (all.len() / ch) as u64, rate, channels: ch, boundaries: p.take_boundaries(), errors: p.take_errors() };
    Ok((all, report))
}

/// The null sink to a WAV file (16-bit or float).
pub fn render_to_wav(sources: &[Source], out: &Path, float: bool, eq: EqSettings) -> Result<RenderReport, DecodeError> {
    let (all, report) = render_to_vec(sources, None, None, eq)?;
    write_wav(out, report.rate, report.channels as u16, &all, if float { WavFormat::F32 } else { WavFormat::I16 })
        .map_err(|e| DecodeError::Io(e.to_string()))?;
    Ok(report)
}
