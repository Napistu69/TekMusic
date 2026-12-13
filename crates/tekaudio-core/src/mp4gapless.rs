//! Gapless info for MP4/M4A (AAC, ALAC), which Symphonia's MP4 reader does not trim.
//!
//! Order: the iTunes `iTunSMPB` tag (written by Apple encoders and most others: delay, padding
//! and the original length), then the first non-empty edit list (`elst`) entry, whose media time
//! is the encoder delay (how FFmpeg marks it). A small read-only box walker, no dependencies.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::decode::Trim;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mp4Gapless {
    pub delay: u32,
    pub padding: u32,
    /// Original (playable) length in frames, when known.
    pub length: Option<u64>,
    pub source: &'static str,
}

impl Mp4Gapless {
    pub fn trim(&self) -> Trim {
        Trim { delay: self.delay, padding: self.padding, length: self.length.unwrap_or(0) }
    }
}

/// Parses an iTunSMPB value: " 00000000 00000840 000001CA 00000000003F31F6 ...".
pub fn parse_itunsmpb(s: &str) -> Option<Mp4Gapless> {
    let f: Vec<u64> = s.split_whitespace().filter_map(|x| u64::from_str_radix(x, 16).ok()).collect();
    if f.len() < 4 {
        return None;
    }
    let (delay, padding, length) = (f[1] as u32, f[2] as u32, f[3]);
    if delay == 0 && padding == 0 && length == 0 {
        return None;
    }
    Some(Mp4Gapless { delay, padding, length: (length > 0).then_some(length), source: "iTunSMPB" })
}

struct BoxHdr {
    kind: [u8; 4],
    body: u64,
    end: u64,
}

fn read_hdr(f: &mut File, pos: u64, limit: u64) -> Option<BoxHdr> {
    if pos + 8 > limit {
        return None;
    }
    f.seek(SeekFrom::Start(pos)).ok()?;
    let mut h = [0u8; 8];
    f.read_exact(&mut h).ok()?;
    let size32 = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
    let kind = [h[4], h[5], h[6], h[7]];
    let (size, body) = match size32 {
        1 => {
            let mut b = [0u8; 8];
            f.read_exact(&mut b).ok()?;
            (u64::from_be_bytes(b), pos + 16)
        }
        0 => (limit - pos, pos + 8),
        s => (s, pos + 8),
    };
    if size < 8 || pos + size > limit {
        return None;
    }
    Some(BoxHdr { kind, body, end: pos + size })
}

fn children(f: &mut File, start: u64, end: u64) -> Vec<BoxHdr> {
    let mut v = Vec::new();
    let mut pos = start;
    while let Some(h) = read_hdr(f, pos, end) {
        pos = h.end;
        v.push(h);
        if v.len() > 4096 {
            break;
        }
    }
    v
}

fn read_body(f: &mut File, h: &BoxHdr, max: usize) -> Option<Vec<u8>> {
    let len = ((h.end - h.body) as usize).min(max);
    f.seek(SeekFrom::Start(h.body)).ok()?;
    let mut b = vec![0u8; len];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

fn find<'a>(v: &'a [BoxHdr], kind: &[u8; 4]) -> Option<&'a BoxHdr> {
    v.iter().find(|h| &h.kind == kind)
}

fn itunsmpb(f: &mut File, moov: &BoxHdr) -> Option<Mp4Gapless> {
    let top = children(f, moov.body, moov.end);
    let udta = find(&top, b"udta")?;
    let u = children(f, udta.body, udta.end);
    let meta = find(&u, b"meta")?;
    // meta is a full box (4 bytes version/flags) in iTunes files.
    let m = children(f, meta.body + 4, meta.end);
    let ilst = find(&m, b"ilst")?;
    for item in children(f, ilst.body, ilst.end) {
        if &item.kind != b"----" {
            continue;
        }
        let parts = children(f, item.body, item.end);
        let name = find(&parts, b"name").and_then(|n| read_body(f, n, 256)).map(|b| String::from_utf8_lossy(b.get(4..).unwrap_or(&[])).to_string());
        if name.as_deref() != Some("iTunSMPB") {
            continue;
        }
        let data = find(&parts, b"data").and_then(|d| read_body(f, d, 1024))?;
        let text = String::from_utf8_lossy(data.get(8..)?).to_string();
        return parse_itunsmpb(&text);
    }
    None
}

fn sound_trak_elst(f: &mut File, moov: &BoxHdr, num_frames: Option<u64>) -> Option<Mp4Gapless> {
    for trak in children(f, moov.body, moov.end).into_iter().filter(|h| &h.kind == b"trak") {
        let t = children(f, trak.body, trak.end);
        let mdia = find(&t, b"mdia")?;
        let md = children(f, mdia.body, mdia.end);
        let hdlr = find(&md, b"hdlr").and_then(|h| read_body(f, h, 16))?;
        if hdlr.get(8..12) != Some(b"soun") {
            continue;
        }
        let edts = find(&t, b"edts")?;
        let e = children(f, edts.body, edts.end);
        let elst = find(&e, b"elst").and_then(|h| read_body(f, h, 4096))?;
        let version = elst[0];
        let count = u32::from_be_bytes(elst.get(4..8)?.try_into().ok()?) as usize;
        let mut pos = 8;
        for _ in 0..count.min(16) {
            let media_time = if version == 1 {
                let mt = i64::from_be_bytes(elst.get(pos + 8..pos + 16)?.try_into().ok()?);
                pos += 20;
                mt
            } else {
                let mt = i32::from_be_bytes(elst.get(pos + 4..pos + 8)?.try_into().ok()?) as i64;
                pos += 12;
                mt
            };
            if media_time < 0 {
                continue; // empty edit
            }
            if media_time == 0 {
                return None;
            }
            let delay = media_time as u32;
            return Some(Mp4Gapless { delay, padding: 0, length: num_frames.map(|n| n.saturating_sub(delay as u64)), source: "edit list" });
        }
    }
    None
}

/// Looks for gapless info in an MP4 file. `num_frames` is the track length the demuxer reports.
pub fn read_mp4_gapless(path: &Path, num_frames: Option<u64>) -> Option<Mp4Gapless> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let top = children(&mut f, 0, len);
    let moov = find(&top, b"moov")?;
    itunsmpb(&mut f, moov).or_else(|| sound_trak_elst(&mut f, moov, num_frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_itunsmpb() {
        let g = parse_itunsmpb(" 00000000 00000840 000001CA 00000000003F31F6 00000000 00000000").unwrap();
        assert_eq!((g.delay, g.padding, g.length), (0x840, 0x1CA, Some(0x3F31F6)));
        assert!(parse_itunsmpb("garbage").is_none());
        assert!(parse_itunsmpb(" 00000000 00000000 00000000 0000000000000000").is_none());
    }
}
