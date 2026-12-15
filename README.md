# TekMusic

**TekMusic** is a free, offline music player and music library for Windows. It plays the music
files already on your computer, keeps them organised, and never connects to the internet.

- Website: https://overseer.ae
- Source code and releases: https://github.com/Napistu69/TekMusic
- Licence: MIT (see [LICENSE](LICENSE))


![TekMusic in the Ember theme, on a Windows PC](docs/screenshots/tekmusic-ember.png)

## What it does

- **Plays** FLAC, ALAC, WAV, AIFF, MP3, AAC (M4A), Ogg Vorbis and Opus.
- **Gapless playback**: albums made to flow from one track into the next play without a click or a pause.
- **Library**: add your music folders. TekMusic reads their tags once and keeps a small local
  database. Rescans skip files that have not changed, follow files you moved, and mark files that
  vanished instead of deleting them. Your music files are never copied or moved.
- **Fast search** across titles, artists, albums and folders, even with tens of thousands of songs.
  Accents are ignored, so "bjork" finds "Björk".
- **Views**: Albums (with cover art), Artists, Tracks, Folders, Playlists and Queue.
- **Queue** with shuffle, repeat all or one, "play next", reordering, and resume where you left off.
- **Playlists**: create, rename and reorder, and import or export UTF-8 `.m3u8` playlists.
- **Synced lyrics** from `.lrc` files (or lyrics stored in the tags), with the current line
  highlighted, click-to-jump and a per-song timing offset.
- **10-band equalizer** (31 Hz to 16 kHz) with presets, your own presets and clipping protection.
  When it is off, the sound passes through untouched.
- **ReplayGain** loudness levelling (Track, Album or Auto). The built-in loudness scanner saves its
  results in the library only. Writing ReplayGain tags into your files is a separate button you
  press yourself.
- **Tag editor**: changes are written only when you press **Save**, with an optional `.bak` backup.
  The audio itself is never re-encoded.
- **TekTribe glass look**: a frameless window, the "Ember" theme (default) and the "Jungle" theme,
  your own colours, font and text size, and sharp scaling on 4K screens.
- **Tray menu** (Play/Pause, Next, Previous, Mini-Player, Quit), a small always-on-top
  **Mini-Player**, and the Windows media keys with the "now playing" overlay.

## Install

Download a release from https://github.com/Napistu69/TekMusic/releases and pick one:

### Windows Installer

Run `TekMusic_0.1.0_x64-setup.exe` and follow the steps. It installs for your user only, and
later versions install over it without breaking your shortcuts.

### Portable zip

Unzip `TekMusic-0.1.0-windows-portable.zip` into any folder, for example on a USB stick, and start
`TekMusic.exe`. Nothing is installed.

`TekMusic-0.1.0-SHA256SUMS.txt` lists the checksums of both downloads so you can check them.

TekMusic uses Microsoft's WebView2, which is already part of Windows 10 and 11. If it is missing,
the installer offers to add it.

## Portable mode

Put an empty file named `portable` (no extension) next to `TekMusic.exe`. TekMusic then keeps its
library, settings and cover-art cache in a `data` folder beside the program instead of in your
Windows user profile. The portable zip already includes this `portable` file.

Without it, TekMusic keeps its data in `%APPDATA%\TekTribe\TekMusic`.

## How to use it

1. Start TekMusic and open **Settings → Library → Add folder**. Pick the folder where your music is.
   TekMusic scans it and shows the songs.
2. Pick a view on the left: **Albums**, **Artists**, **Tracks**, **Folders**, **Playlists** or **Queue**.
3. Double-click a song, album or playlist to play it. Right-click for more choices, such as
   "play next" or "add to playlist".
4. Use the player bar at the bottom for play/pause, next/previous, seek, volume, shuffle and repeat.
5. Open the **equalizer**, **lyrics**, **tag editor** and **ReplayGain** from the player bar or the
   song menu.
6. **Settings** has Library, Playback, Sound, Lyrics, Appearance, Integration, Network and About.
   The Network page is empty on purpose: TekMusic never goes online. The update check in About is off
   by default.

Keyboard shortcuts:

| Keys | Action |
|---|---|
| Space | Play / pause |
| Ctrl + → | Next track |
| Ctrl + ← | Previous track |
| Ctrl + F | Jump to the search box |

### Self-check

Run `TekMusic.exe --diagnose` (or `tekmusic-cli diagnose`). It runs 10 checks without opening a
window or playing sound and prints PASS or FAIL for each. The report is also saved as
`tekmusic-diagnose.txt` in your temporary folder.

## tekmusic-cli

`tekmusic-cli.exe` is the same engine without the window, handy for scripts:

```
tekmusic-cli scan <folder>... [--db FILE]        add folders to the library and scan them
tekmusic-cli scan --all [--db FILE]              rescan every library folder
tekmusic-cli probe <file> [--json]               show format, length, gapless info and tags
tekmusic-cli search <words> [--limit N] [--db FILE]
tekmusic-cli render <out.wav> <file>... [--float] [--eq PRESET]
                                                 play files gaplessly into a WAV (no sound card)
tekmusic-cli replaygain <file>... [--album] [--write-tags] [--backup]
tekmusic-cli replaygain --library [--write-tags] [--backup] [--db FILE]
                                                 measure loudness; tags are written only with --write-tags
tekmusic-cli diagnose                            the 10-point self-check (exit 0 = all pass)
tekmusic-cli --version
```

## Privacy

No account, no cloud, no telemetry, no ads, and no network connections of any kind. TekMusic
contains no networking code at all, which the build checks on every change.

## Build from source

You need Rust (stable), Node.js 22, CMake (to build the Opus decoder), and on Linux the Tauri
libraries (`libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libasound2-dev`).

```
cd ui && npm ci && npm run build && cd ..
cargo test --workspace
cargo build --release -p tekmusic-cli
npx --prefix ui tauri build --bundles nsis
```

`python3 scripts/license_audit.py` checks every dependency's licence and rewrites
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). See [NOTICE](NOTICE) for the parts under MPL-2.0.

## Licence

MIT. Copyright (c) 2026 Napištu / TekTribe Ecosystem. See [LICENSE](LICENSE).
