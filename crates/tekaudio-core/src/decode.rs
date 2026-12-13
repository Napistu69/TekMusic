//! Decoding with Symphonia (plus libopus for Opus), to interleaved f32.
//!
//! Gapless: Symphonia trims encoder delay and padding for MP3 (LAME/Xing), FLAC, WAV/AIFF,
//! Vorbis and Opus pre-skip. MP4 (AAC/ALAC in .m4a) has no demuxer trim in Symphonia, so the
//! caller passes the iTunSMPB delay/padding as a `Trim` and we cut it here, sample exact.

use std::fs::File;
use std::path::Path;
use std::sync::OnceLock;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

#[derive(Debug)]
pub enum DecodeError {
    Io(String),
    Unsupported(String),
    Decode(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DecodeError::Io(e) => write!(f, "could not read the file: {e}"),
            DecodeError::Unsupported(e) => write!(f, "format not supported: {e}"),
            DecodeError::Decode(e) => write!(f, "could not decode: {e}"),
        }
    }
}
impl std::error::Error for DecodeError {}

/// Extra samples to cut at the start (encoder delay) and end (padding), per channel.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Trim {
    pub delay: u32,
    pub padding: u32,
    /// Exact playable length in frames when known (iTunSMPB); 0 = work it out from delay/padding.
    #[serde(default)]
    pub length: u64,
}

impl Trim {
    pub fn is_none(&self) -> bool {
        self.delay == 0 && self.padding == 0 && self.length == 0
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    /// Playable frames after gapless trim, when the container says.
    pub frames: Option<u64>,
    pub codec: String,
    pub container: String,
    pub bits_per_sample: Option<u32>,
    /// Delay/padding the demuxer already trims (MP3 LAME tag, Opus pre-skip...).
    pub native_delay: Option<u32>,
    pub native_padding: Option<u32>,
}

impl AudioInfo {
    pub fn duration_ms(&self) -> Option<u64> {
        self.frames.map(|f| f * 1000 / self.sample_rate.max(1) as u64)
    }
}

/// Symphonia's codecs plus libopus.
pub fn codecs() -> &'static CodecRegistry {
    static REG: OnceLock<CodecRegistry> = OnceLock::new();
    REG.get_or_init(|| {
        let mut r = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut r);
        #[cfg(feature = "opus")]
        r.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        r
    })
}

/// Which codecs this build can decode (for the self-check and About box).
pub fn supported_codecs() -> Vec<&'static str> {
    let mut v = vec!["FLAC", "MP3", "Vorbis", "PCM (WAV/AIFF)", "ALAC", "AAC-LC"];
    if cfg!(feature = "opus") {
        v.push("Opus");
    }
    v
}

pub struct Decoder {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    pub info: AudioInfo,
    trim: Trim,
    /// Frames still to drop at the head (external trim).
    skip: u64,
    /// Frames delivered so far (after head trim).
    delivered: u64,
    /// Stop after this many frames (external tail trim), when known.
    limit: Option<u64>,
    /// Decoded but not yet handed out (interleaved).
    pending: Vec<f32>,
    pending_pos: usize,
    scratch: Vec<f32>,
    done: bool,
}

impl Decoder {
    /// Opens a file. For MP4/M4A with no trim given, the iTunSMPB tag or edit list is used.
    pub fn open(path: &Path, trim: Trim) -> Result<Self, DecodeError> {
        let file = File::open(path).map_err(|e| DecodeError::Io(format!("{}: {e}", path.display())))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let reader = symphonia::default::get_probe()
            .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let mut trim = trim;
        if trim.is_none() && reader.format_info().short_name == "isomp4" {
            let n = reader.default_track(TrackType::Audio).and_then(|t| t.num_frames);
            if let Some(g) = crate::mp4gapless::read_mp4_gapless(path, n) {
                trim = g.trim();
            }
        }
        Self::from_reader(reader, trim)
    }

    fn from_reader(reader: Box<dyn FormatReader>, trim: Trim) -> Result<Self, DecodeError> {
        let container = reader.format_info().short_name.to_string();
        let track = reader
            .default_track(TrackType::Audio)
            .ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".into()))?
            .clone();
        let track_id = track.id;
        let num_frames = track.num_frames;
        let native_delay = track.delay;
        let native_padding = track.padding;
        let decoder = codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
        let codec = decoder.codec_info().short_name.to_string();
        let sample_rate = params.sample_rate.unwrap_or(44_100);
        let channels = params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(2);
        // num_frames for MP3/Opus already excludes delay+padding when Symphonia trims them.
        let total = if trim.length > 0 {
            Some(trim.length)
        } else {
            num_frames.map(|n| n.saturating_sub(trim.delay as u64 + trim.padding as u64))
        };
        let info = AudioInfo {
            sample_rate,
            channels,
            frames: total,
            codec,
            container,
            bits_per_sample: params.bits_per_sample,
            native_delay,
            native_padding,
        };
        let limit = if trim.padding > 0 || trim.length > 0 { total } else { None };
        Ok(Self {
            reader,
            decoder,
            track_id,
            info,
            trim,
            skip: trim.delay as u64,
            delivered: 0,
            limit,
            pending: Vec::new(),
            pending_pos: 0,
            scratch: Vec::new(),
            done: false,
        })
    }

    pub fn channels(&self) -> usize {
        self.info.channels as usize
    }

    /// Fills `out` (interleaved, a whole number of frames) and returns frames written.
    /// Returns 0 only at the end of the file.
    pub fn read(&mut self, out: &mut [f32]) -> Result<usize, DecodeError> {
        let ch = self.channels();
        let want = out.len() / ch;
        let mut got = 0;
        while got < want {
            if self.pending_pos >= self.pending.len() {
                if self.done || !self.decode_next()? {
                    break;
                }
                continue;
            }
            let avail = (self.pending.len() - self.pending_pos) / ch;
            let mut n = avail.min(want - got);
            if let Some(limit) = self.limit {
                n = n.min(limit.saturating_sub(self.delivered) as usize);
                if n == 0 {
                    self.done = true;
                    self.pending.clear();
                    self.pending_pos = 0;
                    break;
                }
            }
            out[got * ch..(got + n) * ch].copy_from_slice(&self.pending[self.pending_pos..self.pending_pos + n * ch]);
            self.pending_pos += n * ch;
            self.delivered += n as u64;
            got += n;
        }
        Ok(got)
    }

    /// Decodes one packet into `pending`. False at the end of the stream.
    fn decode_next(&mut self) -> Result<bool, DecodeError> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => {
                    self.done = true;
                    return Ok(false);
                }
                Err(SymError::ResetRequired) => {
                    self.done = true;
                    return Ok(false);
                }
                Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
                    self.done = true;
                    return Ok(false);
                }
                Err(e) => return Err(DecodeError::Decode(e.to_string())),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(buf) => {
                    let ch = buf.spec().channels().count().max(1);
                    self.scratch.clear();
                    buf.copy_to_vec_interleaved(&mut self.scratch);
                    // Channel layout can change mid-stream (rare); remember the new count.
                    self.info.channels = ch as u16;
                    let frames = self.scratch.len() / ch;
                    let drop = (self.skip.min(frames as u64)) as usize;
                    self.skip -= drop as u64;
                    if drop == frames {
                        continue;
                    }
                    self.pending.clear();
                    self.pending.extend_from_slice(&self.scratch[drop * ch..]);
                    self.pending_pos = 0;
                    return Ok(true);
                }
                Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
                Err(e) => return Err(DecodeError::Decode(e.to_string())),
            }
        }
    }

    /// Seeks to a frame (after trim). Returns the frame actually reached.
    pub fn seek(&mut self, frame: u64) -> Result<u64, DecodeError> {
        let rate = self.info.sample_rate as f64;
        let target = frame + self.trim.delay as u64;
        let secs = target as f64 / rate;
        let time = Time::try_from_secs_f64(secs).unwrap_or_default();
        let seeked = self
            .reader
            .seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track_id) })
            .map_err(|e| DecodeError::Decode(e.to_string()))?;
        self.decoder.reset();
        self.pending.clear();
        self.pending_pos = 0;
        self.done = false;
        // The reader lands on or before the target; drop the difference so we are sample exact.
        let actual = seeked.actual_ts.get().max(0) as u64;
        let req = seeked.required_ts.get().max(0) as u64;
        let tb_frames = |ts: u64| -> u64 {
            match self.reader.tracks().iter().find(|t| t.id == self.track_id).and_then(|t| t.time_base) {
                Some(tb) => (ts as u128 * tb.numer.get() as u128 * self.info.sample_rate as u128 / tb.denom.get() as u128) as u64,
                None => ts,
            }
        };
        let actual_f = tb_frames(actual);
        let req_f = tb_frames(req).max(target);
        self.skip = req_f.saturating_sub(actual_f);
        self.delivered = req_f.saturating_sub(self.trim.delay as u64);
        Ok(self.delivered)
    }

    /// Decodes everything (tests and loudness scans).
    pub fn read_all(&mut self) -> Result<Vec<f32>, DecodeError> {
        let mut all = Vec::new();
        let mut buf = vec![0f32; 4096 * self.channels().max(1)];
        loop {
            let ch = self.channels();
            if buf.len() % ch != 0 {
                buf = vec![0f32; 4096 * ch];
            }
            let n = self.read(&mut buf)?;
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n * ch]);
        }
        Ok(all)
    }
}

/// Reads the container's technical info without decoding audio.
pub fn probe(path: &Path) -> Result<AudioInfo, DecodeError> {
    Decoder::open(path, Trim::default()).map(|d| d.info)
}
