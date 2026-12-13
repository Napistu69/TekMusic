//! Real-time playback: an engine thread renders the gapless pipeline into the lock-free ring;
//! the output callback (cpal, or the null output) plays it. The UI talks to the engine through
//! commands and reads status/events; it never waits on audio.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::eq::EqSettings;
use crate::output::{start_output, OutputInfo, Shared};
use crate::pipeline::{Boundary, Pipeline, Source};
use crate::ring::{audio_ring, push_frames, AudioProducer};

enum Cmd {
    Load(Vec<Source>, bool),
    Append(Vec<Source>),
    ClearUpcoming,
    Play,
    Pause,
    Toggle,
    Stop,
    SeekMs(u64),
    SetEq(EqSettings),
    Shutdown,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum PlayerEvent {
    TrackStarted { token: u64 },
    QueueEnded,
    Error { token: u64, path: String, message: String },
    DeviceChanged { device: String },
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PlayerStatus {
    pub playing: bool,
    pub token: Option<u64>,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub device: String,
    pub backend: String,
    pub sample_rate: u32,
    pub channels: usize,
    pub underruns: u64,
    pub upcoming: Vec<u64>,
    pub eq_enabled: bool,
}

pub struct Player {
    tx: Sender<Cmd>,
    status: Arc<Mutex<PlayerStatus>>,
    events: Mutex<Receiver<PlayerEvent>>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// How far ahead of the speaker the engine renders. Small, so EQ changes are heard quickly;
/// gapless does not depend on it (the next track is decoded into the same stream).
const AHEAD_SECS: f32 = 0.35;
const RING_SECS: f32 = 2.0;

impl Player {
    /// Starts the engine and opens the default output device (or the null output).
    pub fn new(eq: EqSettings, prefer_null: bool) -> Self {
        let (tx, rx) = channel();
        let (etx, erx) = channel();
        let shared = Shared::new();
        let status = Arc::new(Mutex::new(PlayerStatus::default()));
        let (sh, st) = (shared.clone(), status.clone());
        let thread = std::thread::Builder::new()
            .name("tekaudio-engine".into())
            .spawn(move || Engine::run(rx, etx, sh, st, eq, prefer_null))
            .expect("spawn engine thread");
        Self { tx, status, events: Mutex::new(erx), shared, thread: Some(thread) }
    }

    /// Replaces everything with these sources (the first may carry a resume position).
    pub fn load(&self, sources: Vec<Source>, play: bool) {
        let _ = self.tx.send(Cmd::Load(sources, play));
    }
    /// Adds sources after the current one, gapless.
    pub fn append(&self, sources: Vec<Source>) {
        let _ = self.tx.send(Cmd::Append(sources));
    }
    pub fn clear_upcoming(&self) {
        let _ = self.tx.send(Cmd::ClearUpcoming);
    }
    pub fn play(&self) {
        let _ = self.tx.send(Cmd::Play);
    }
    pub fn pause(&self) {
        let _ = self.tx.send(Cmd::Pause);
    }
    pub fn toggle(&self) {
        let _ = self.tx.send(Cmd::Toggle);
    }
    pub fn stop(&self) {
        let _ = self.tx.send(Cmd::Stop);
    }
    pub fn seek_ms(&self, ms: u64) {
        let _ = self.tx.send(Cmd::SeekMs(ms));
    }
    pub fn set_eq(&self, eq: EqSettings) {
        let _ = self.tx.send(Cmd::SetEq(eq));
    }
    /// 0.0..=1.0 linear-in-loudness slider; mapped to a gentle log taper.
    pub fn set_volume(&self, v: f32) {
        self.shared.volume_bits.store(volume_taper(v).to_bits(), Ordering::Relaxed);
    }
    pub fn status(&self) -> PlayerStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
    pub fn poll_events(&self) -> Vec<PlayerEvent> {
        match self.events.lock() {
            Ok(rx) => rx.try_iter().collect(),
            Err(_) => vec![],
        }
    }
}

/// Slider position (0..1) to amplitude: about -50 dB at the bottom, cubic taper, 0 = silence.
pub fn volume_taper(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * v
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Engine {
    shared: Arc<Shared>,
    status: Arc<Mutex<PlayerStatus>>,
    events: Sender<PlayerEvent>,
    prod: AudioProducer,
    slot: Arc<Mutex<Option<AudioProducer>>>,
    info: OutputInfo,
    pipeline: Pipeline,
    markers: VecDeque<Boundary>,
    base: u64,
    current: Option<Boundary>,
    sources: HashMap<u64, Source>,
    playing: bool,
    prefer_null: bool,
    ended_sent: bool,
}

impl Engine {
    fn open_output(shared: &Arc<Shared>, prefer_null: bool, slot: &Arc<Mutex<Option<AudioProducer>>>) -> (OutputInfo, AudioProducer) {
        let s2 = slot.clone();
        let info = start_output(shared.clone(), prefer_null, move |rate, ch| {
            let (p, c) = audio_ring(rate, ch, RING_SECS);
            *s2.lock().unwrap() = Some(p);
            c
        });
        let prod = slot.lock().unwrap().take().unwrap_or_else(|| audio_ring(info.rate, info.channels, RING_SECS).0);
        (info, prod)
    }

    fn run(rx: Receiver<Cmd>, events: Sender<PlayerEvent>, shared: Arc<Shared>, status: Arc<Mutex<PlayerStatus>>, eq: EqSettings, prefer_null: bool) {
        let slot = Arc::new(Mutex::new(None));
        let (info, prod) = Self::open_output(&shared, prefer_null, &slot);
        let pipeline = Pipeline::new(info.rate, info.channels, eq);
        let mut e = Engine {
            shared,
            status,
            events,
            prod,
            slot,
            info,
            pipeline,
            markers: VecDeque::new(),
            base: 0,
            current: None,
            sources: HashMap::new(),
            playing: false,
            prefer_null,
            ended_sent: true,
        };
        let _ = e.events.send(PlayerEvent::DeviceChanged { device: e.info.device.clone() });
        let mut last_status = Instant::now() - Duration::from_secs(1);
        loop {
            let wait = if e.playing { Duration::from_millis(10) } else { Duration::from_millis(40) };
            match rx.recv_timeout(wait) {
                Ok(Cmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(cmd) => e.handle(cmd),
                Err(RecvTimeoutError::Timeout) => {}
            }
            while let Ok(cmd) = rx.try_recv() {
                if matches!(cmd, Cmd::Shutdown) {
                    e.shutdown();
                    return;
                }
                e.handle(cmd);
            }
            if e.shared.device_lost.load(Ordering::Relaxed) {
                e.reopen_output();
            }
            e.fill();
            if last_status.elapsed() >= Duration::from_millis(25) {
                e.update_status();
                last_status = Instant::now();
            }
        }
        e.shutdown();
    }

    fn shutdown(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }

    fn flush(&mut self) {
        let gen = self.shared.flush_gen.load(Ordering::Acquire) + 1;
        self.shared.flush_gen.store(gen, Ordering::Release);
        let t = Instant::now();
        while self.shared.flush_ack.load(Ordering::Acquire) != gen && t.elapsed() < Duration::from_millis(400) {
            std::thread::sleep(Duration::from_millis(1));
        }
        self.base = self.pipeline.produced_frames();
        self.markers.clear();
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Load(srcs, play) => {
                self.flush();
                self.pipeline.clear_all();
                self.base = 0;
                self.current = None;
                self.sources.clear();
                for s in srcs {
                    self.sources.insert(s.token, s.clone());
                    self.pipeline.push(s);
                }
                self.ended_sent = false;
                self.set_playing(play);
            }
            Cmd::Append(srcs) => {
                for s in srcs {
                    self.sources.insert(s.token, s.clone());
                    self.pipeline.push(s);
                }
                self.ended_sent = false;
            }
            Cmd::ClearUpcoming => self.pipeline.clear_upcoming(),
            Cmd::Play => self.set_playing(true),
            Cmd::Pause => self.set_playing(false),
            Cmd::Toggle => self.set_playing(!self.playing),
            Cmd::Stop => {
                self.flush();
                self.pipeline.clear_all();
                self.base = 0;
                self.current = None;
                self.set_playing(false);
                self.ended_sent = true;
            }
            Cmd::SeekMs(ms) => {
                if let Some(cur) = self.current.clone() {
                    self.flush();
                    let frame = ms * cur.source_rate as u64 / 1000;
                    if let Err(err) = self.pipeline.seek_current(frame) {
                        let _ = self.events.send(PlayerEvent::Error { token: cur.token, path: String::new(), message: err.to_string() });
                    }
                    // Upcoming sources were decoded ahead into the old stream; re-queue them.
                    let upcoming = self.pipeline.upcoming_tokens();
                    self.pipeline.clear_upcoming();
                    for t in upcoming {
                        if let Some(s) = self.sources.get(&t) {
                            let mut s = s.clone();
                            s.start_frame = 0;
                            self.pipeline.push(s);
                        }
                    }
                }
            }
            Cmd::SetEq(eq) => self.pipeline.set_eq(eq),
            Cmd::Shutdown => {}
        }
    }

    fn set_playing(&mut self, on: bool) {
        self.playing = on;
        self.shared.paused.store(!on, Ordering::Relaxed);
    }

    fn reopen_output(&mut self) {
        let pos = self.position();
        self.shared.stop.store(true, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(60));
        self.shared.stop.store(false, Ordering::Relaxed);
        self.shared.device_lost.store(false, Ordering::Relaxed);
        self.shared.flush_gen.store(0, Ordering::Release);
        self.shared.flush_ack.store(0, Ordering::Release);
        self.shared.consumed.store(0, Ordering::Release);
        let (info, prod) = Self::open_output(&self.shared, self.prefer_null, &self.slot);
        self.prod = prod;
        let eq = self.pipeline.eq_settings().clone();
        let upcoming = self.pipeline.upcoming_tokens();
        self.pipeline = Pipeline::new(info.rate, info.channels, eq);
        self.base = 0;
        self.markers.clear();
        if let (Some(cur), Some((_, frame))) = (self.current.take(), pos) {
            if let Some(s) = self.sources.get(&cur.token) {
                let mut s = s.clone();
                s.start_frame = frame;
                self.pipeline.push(s);
            }
        }
        for t in upcoming {
            if let Some(s) = self.sources.get(&t) {
                let mut s = s.clone();
                s.start_frame = 0;
                self.pipeline.push(s);
            }
        }
        self.pipeline.fade_in();
        let _ = self.events.send(PlayerEvent::DeviceChanged { device: info.device.clone() });
        self.info = info;
    }

    fn fill(&mut self) {
        let ch = self.info.channels;
        let cap = self.prod.buffer().capacity();
        let target = (self.info.rate as f32 * AHEAD_SECS) as usize * ch;
        let mut buf = [0f32; 1024 * 8];
        let chunk = (buf.len() / ch) * ch;
        let mut guard = 0;
        loop {
            let buffered = cap - self.prod.slots();
            if buffered >= target || self.prod.slots() < chunk || guard > 64 {
                break;
            }
            guard += 1;
            let n = self.pipeline.render(&mut buf[..chunk]);
            for b in self.pipeline.take_boundaries() {
                self.markers.push_back(b);
            }
            for err in self.pipeline.take_errors() {
                let _ = self.events.send(PlayerEvent::Error { token: err.token, path: err.path, message: err.message });
            }
            if n == 0 {
                break;
            }
            let pushed = push_frames(&mut self.prod, &buf[..n * ch], ch);
            debug_assert_eq!(pushed, n * ch);
        }
    }

    /// Output frame (pipeline clock) the speaker is at right now.
    fn speaker_frame(&self) -> u64 {
        self.base + self.shared.consumed.load(Ordering::Acquire)
    }

    /// (token, source frame) now playing.
    fn position(&self) -> Option<(u64, u64)> {
        let cur = self.current.as_ref()?;
        let f = self.speaker_frame().saturating_sub(cur.frame);
        let src = f as u128 * cur.source_rate as u128 / self.info.rate.max(1) as u128;
        Some((cur.token, cur.start_frame + src as u64))
    }

    fn update_status(&mut self) {
        let now = self.speaker_frame();
        while self.markers.front().is_some_and(|m| m.frame <= now) {
            let m = self.markers.pop_front().unwrap();
            let changed = self.current.as_ref().map(|c| c.token) != Some(m.token);
            self.current = Some(m.clone());
            if changed {
                let _ = self.events.send(PlayerEvent::TrackStarted { token: m.token });
            }
        }
        let buffered = self.prod.buffer().capacity() - self.prod.slots();
        if self.pipeline.is_idle() && buffered == 0 && self.markers.is_empty() && !self.ended_sent {
            // The last track has finished in the speaker.
            if self.current.as_ref().is_some_and(|c| c.frames.is_none_or(|f| now >= c.frame + f)) || self.current.is_none() {
                self.ended_sent = true;
                self.current = None;
                self.set_playing(false);
                let _ = self.events.send(PlayerEvent::QueueEnded);
            }
        }
        let (token, position_ms, duration_ms) = match (&self.current, self.position()) {
            (Some(c), Some((t, frame))) => {
                let pos = frame * 1000 / c.source_rate.max(1) as u64;
                let dur = c.frames.map(|f| c.start_frame * 1000 / c.source_rate.max(1) as u64 + f * 1000 / self.info.rate.max(1) as u64);
                (Some(t), dur.map_or(pos, |d| pos.min(d)), dur)
            }
            _ => (None, 0, None),
        };
        let st = PlayerStatus {
            playing: self.playing,
            token,
            position_ms,
            duration_ms,
            device: self.info.device.clone(),
            backend: self.info.backend.clone(),
            sample_rate: self.info.rate,
            channels: self.info.channels,
            underruns: self.shared.underruns.load(Ordering::Relaxed),
            upcoming: self.pipeline.upcoming_tokens(),
            eq_enabled: self.pipeline.eq_settings().enabled,
        };
        if let Ok(mut s) = self.status.lock() {
            *s = st;
        }
    }
}
