//! Minimal WAV writer/reader for the offline "null sink" renderer and tests.

use std::io::{Read, Write};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WavFormat {
    I16,
    F32,
}

pub fn write_wav(path: &Path, rate: u32, channels: u16, samples: &[f32], fmt: WavFormat) -> std::io::Result<()> {
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let (tag, bits): (u16, u16) = match fmt {
        WavFormat::I16 => (1, 16),
        WavFormat::F32 => (3, 32),
    };
    let block = channels * bits / 8;
    let data_len = (samples.len() * (bits as usize / 8)) as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_len).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&tag.to_le_bytes())?;
    f.write_all(&channels.to_le_bytes())?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * block as u32).to_le_bytes())?;
    f.write_all(&block.to_le_bytes())?;
    f.write_all(&bits.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&data_len.to_le_bytes())?;
    for s in samples {
        match fmt {
            WavFormat::I16 => f.write_all(&f32_to_i16(*s).to_le_bytes())?,
            WavFormat::F32 => f.write_all(&s.to_le_bytes())?,
        }
    }
    f.flush()
}

pub fn f32_to_i16(s: f32) -> i16 {
    (s.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Reads a PCM16 or float32 WAV: (rate, channels, interleaved samples).
pub fn read_wav(path: &Path) -> std::io::Result<(u32, u16, Vec<f32>)> {
    let mut b = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut b)?;
    let bad = || std::io::Error::new(std::io::ErrorKind::InvalidData, "not a PCM16/float32 WAV");
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err(bad());
    }
    let (mut pos, mut rate, mut ch, mut tag, mut bits) = (12usize, 0u32, 0u16, 0u16, 0u16);
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = pos + 8;
        if id == b"fmt " {
            tag = u16::from_le_bytes([b[body], b[body + 1]]);
            ch = u16::from_le_bytes([b[body + 2], b[body + 3]]);
            rate = u32::from_le_bytes(b[body + 4..body + 8].try_into().unwrap());
            bits = u16::from_le_bytes([b[body + 14], b[body + 15]]);
        } else if id == b"data" {
            let end = (body + len).min(b.len());
            let d = &b[body..end];
            let s: Vec<f32> = match (tag, bits) {
                (1, 16) => d.chunks_exact(2).map(|x| i16::from_le_bytes([x[0], x[1]]) as f32 / 32767.0).collect(),
                (3, 32) => d.chunks_exact(4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]])).collect(),
                _ => return Err(bad()),
            };
            return Ok((rate, ch, s));
        }
        pos = body + len + (len & 1);
    }
    Err(bad())
}
