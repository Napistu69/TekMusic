#!/usr/bin/env python3
"""Make the tiny gapless test fixtures in crates/tekaudio-core/tests/fixtures (needs ffmpeg).

One continuous signal (a slow 300 Hz -> 3 kHz chirp, stereo, 48 kHz, 16-bit) is cut into three
parts of odd lengths and each part is encoded on its own in every v0.1 format. A gapless player
must play part1+part2+part3 and get back the original signal with the exact same length.
A chirp (not a plain sine) is used so that a shift of even one sample shows up as a large error.

reference.wav is the whole signal; parts.txt lists each part's frame count.
M4A/AAC gets an iTunSMPB tag (encoder delay and padding) written by the
"set_itunsmpb" example in tekmusic-core, exactly as Apple encoders do.
"""
import math
import struct
import subprocess
import sys
import wave
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "crates" / "tekaudio-core" / "tests" / "fixtures"
RATE = 48000
PARTS = [12011, 11987, 12002]
F0, F1 = 300.0, 3000.0
AMP = 0.5


def signal(total):
    dur = total / RATE
    k = (F1 - F0) / dur
    out = []
    for n in range(total):
        t = n / RATE
        ph = 2 * math.pi * (F0 * t + 0.5 * k * t * t)
        left = AMP * math.sin(ph)
        right = AMP * math.sin(ph + math.pi / 3)
        out.append((round(left * 32767), round(right * 32767)))
    return out


def write_wav(path, frames):
    with wave.open(str(path), "wb") as w:
        w.setnchannels(2)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(b"".join(struct.pack("<hh", l, r) for l, r in frames))


def ff(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    total = sum(PARTS)
    sig = signal(total)
    write_wav(OUT / "reference.wav", sig)
    (OUT / "parts.txt").write_text("\n".join(str(p) for p in PARTS) + "\n")
    start = 0
    for i, n in enumerate(PARTS, 1):
        src = OUT / f"part{i}.wav"
        write_wav(src, sig[start:start + n])
        start += n
        stem = OUT / f"part{i}"
        ff("-i", str(src), "-c:a", "flac", f"{stem}.flac")
        ff("-i", str(src), "-c:a", "pcm_s16be", f"{stem}.aiff")
        ff("-i", str(src), "-c:a", "libmp3lame", "-b:a", "192k", f"{stem}.mp3")
        ff("-i", str(src), "-c:a", "libvorbis", "-q:a", "6", f"{stem}.ogg")
        ff("-i", str(src), "-c:a", "libopus", "-b:a", "160k", f"{stem}.opus")
        ff("-i", str(src), "-c:a", "alac", f"{stem}-alac.m4a")
        ff("-i", str(src), "-c:a", "aac", "-b:a", "192k", f"{stem}-aac.m4a")
    print("wrote fixtures to", OUT)


if __name__ == "__main__":
    sys.exit(main())
