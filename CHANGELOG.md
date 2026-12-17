# Changelog

All notable changes to TekMusic. Version numbers follow semantic versioning (major.minor.patch).

## 0.1.2 - 2026-12-17
- NOTICE records Napištu's Dec 17, 2026 exception: TekMusic may keep shipping unmodified Symphonia under MPL-2.0. TekMusic's own code stays MIT. The portable zip carries the new NOTICE. The program itself works the same as 0.1.1.

## 0.1.1 - 2026-12-15
- option-ext (MPL-2.0) is replaced by an MIT version in patches/option-ext, and the licence audit counts only what is compiled into the app. Symphonia (MPL-2.0) still ships; README screenshot added.
- Jungle theme accent changed to #55FF00 (was #005500); other Jungle colours unchanged.

## 0.1.0 - 2026-12-13

First release.

- Plays FLAC, ALAC, WAV, AIFF, MP3, AAC (M4A), Ogg Vorbis and Opus, gaplessly: albums that flow
  from track to track play without a click or a gap (encoder padding is trimmed, including AAC in M4A).
- Library: add your music folders; TekMusic reads the tags once and keeps a local database.
  Rescans skip unchanged files, follow moved files (play counts and ratings move with them) and mark
  vanished files instead of deleting them. Search is instant, even with 50,000+ songs, and ignores accents.
- Views: Albums (with cover art from the file or a cover.jpg in the folder), Artists, Tracks, Folders,
  Playlists and Queue.
- Queue with shuffle, repeat (all or one), play next, reorder, and resume where you left off.
- Playlists: create, rename, reorder, and import/export UTF-8 .m3u8 files with relative paths.
- Synced lyrics from .lrc files (or lyrics in the tags), with the current line highlighted, word timing,
  click-to-jump and a per-song offset if lines are early or late.
- 10-band equalizer (31 Hz to 16 kHz, +/-12 dB) with presets, your own presets, a live curve and
  automatic clipping protection. Off means the sound passes through untouched.
- ReplayGain: Track, Album or Auto mode with preamp and clipping prevention; reads ReplayGain and Opus
  R128 tags. The built-in loudness scanner (EBU R128) saves results in the library only; writing tags
  into the files is a separate, explicit button.
- Tag editor: changes are written only when you press Save, through a checked temporary copy, with an
  optional .bak backup. The audio itself is never re-encoded.
- Frameless glass window with the 34 px title bar, "Ember" (default) and "Jungle" themes, custom
  colours, font and text size, "Reduce glass effects", and sharp scaling on 4K screens.
- Tray menu (Play/Pause, Next, Previous, Mini-Player, Quit), an always-on-top Mini-Player, and Windows
  media keys with the "now playing" overlay.
- Self-check: `TekMusic.exe --diagnose` and `tekmusic-cli diagnose` run 10 offline checks.
- Command-line tool `tekmusic-cli`: scan, probe, search, render (play into a WAV), replaygain, diagnose.
- No account, no cloud, no telemetry, no network connections. MIT licensed.
