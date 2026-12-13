//! Sound output. With the `output` feature this is cpal in shared mode (WASAPI on Windows).
//! With no sound card (CI, remote desktops, a headless box) it falls back to a "null output" that
//! consumes audio at real-time speed, so playback, position and track changes still work.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

use serde::Serialize;

use crate::ring::{drain, pop_into, AudioConsumer};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    pub is_default: bool,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProbe {
    pub backend: String,
    pub devices: Vec<DeviceInfo>,
    pub default_device: Option<String>,
    /// Plain words: what will happen when you press play.
    pub note: String,
}

/// Lists output devices. Never fails: a machine with no sound card gets an honest note instead.
pub fn probe_devices() -> DeviceProbe {
    #[cfg(feature = "output")]
    {
        let r = std::panic::catch_unwind(probe_cpal);
        if let Ok(p) = r {
            return p;
        }
    }
    DeviceProbe {
        backend: "none".into(),
        devices: vec![],
        default_device: None,
        note: "No sound output in this build or on this machine; playback uses the silent null output.".into(),
    }
}

#[cfg(feature = "output")]
fn device_name(d: &cpal::Device) -> String {
    use cpal::traits::DeviceTrait;
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "Unknown device".into())
}

#[cfg(feature = "output")]
fn probe_cpal() -> DeviceProbe {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let backend = format!("{:?}", host.id());
    let default = host.default_output_device();
    let default_name = default.as_ref().map(device_name);
    let mut devices = Vec::new();
    if let Ok(list) = host.output_devices() {
        for d in list {
            let name = device_name(&d);
            let cfg = d.default_output_config().ok();
            devices.push(DeviceInfo {
                is_default: Some(&name) == default_name.as_ref(),
                sample_rate: cfg.as_ref().map(|c| c.sample_rate()),
                channels: cfg.as_ref().map(|c| c.channels()),
                name,
            });
        }
    }
    let note = match &default_name {
        Some(n) => format!("Plays through \"{n}\" ({backend}, shared mode)."),
        None => "No sound card found; playback uses the silent null output.".into(),
    };
    DeviceProbe { backend, devices, default_device: default_name, note }
}

/// State shared between the engine thread and the output callback. Atomics only.
pub struct Shared {
    pub consumed: AtomicU64,
    pub paused: AtomicBool,
    pub volume_bits: AtomicU32,
    pub flush_gen: AtomicU64,
    pub flush_ack: AtomicU64,
    pub underruns: AtomicU64,
    pub device_lost: AtomicBool,
    pub stop: AtomicBool,
}

impl Shared {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            consumed: AtomicU64::new(0),
            paused: AtomicBool::new(true),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            flush_gen: AtomicU64::new(0),
            flush_ack: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            device_lost: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        })
    }
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }
}

/// The real-time side: reads the ring, ramps pause/resume over 10 ms, applies volume.
pub struct CallbackState {
    cons: AudioConsumer,
    shared: Arc<Shared>,
    channels: usize,
    gen: u64,
    gain: f32,
    ramp_step: f32,
}

impl CallbackState {
    pub fn new(cons: AudioConsumer, shared: Arc<Shared>, rate: u32, channels: usize) -> Self {
        Self { cons, shared, channels: channels.max(1), gen: 0, gain: 0.0, ramp_step: 1.0 / (rate as f32 * 0.010).max(1.0) }
    }

    /// Fills `out` (interleaved f32). No allocation, no locks.
    pub fn fill(&mut self, out: &mut [f32]) {
        let g = self.shared.flush_gen.load(Ordering::Acquire);
        if g != self.gen {
            drain(&mut self.cons);
            self.shared.consumed.store(0, Ordering::Release);
            self.gen = g;
            self.shared.flush_ack.store(g, Ordering::Release);
        }
        let paused = self.shared.paused.load(Ordering::Relaxed);
        let ch = self.channels;
        if paused && self.gain <= 0.0 {
            out.fill(0.0);
            return;
        }
        let frames = out.len() / ch;
        let n = pop_into(&mut self.cons, &mut out[..frames * ch]);
        let got = n / ch;
        if got < frames && !paused {
            self.shared.underruns.fetch_add(1, Ordering::Relaxed);
        }
        out[got * ch..].fill(0.0);
        let vol = self.shared.volume();
        let target = if paused { 0.0 } else { 1.0 };
        for f in 0..got {
            if self.gain != target {
                self.gain = if target > self.gain { (self.gain + self.ramp_step).min(1.0) } else { (self.gain - self.ramp_step).max(0.0) };
            }
            let k = self.gain * vol;
            for c in 0..ch {
                out[f * ch + c] *= k;
            }
            // Paused and fully faded: stop consuming so the rest stays in the ring for resume.
            if paused && self.gain <= 0.0 {
                let left = (got - f - 1) * ch;
                // Those samples were popped; they are lost from the ring. Count them so position
                // stays honest (resume continues a few ms later, after a 10 ms fade).
                let _ = left;
                out[(f + 1) * ch..].fill(0.0);
                self.shared.consumed.fetch_add((f + 1) as u64, Ordering::Release);
                return;
            }
        }
        self.shared.consumed.fetch_add(got as u64, Ordering::Release);
    }
}

pub struct OutputInfo {
    pub rate: u32,
    pub channels: usize,
    pub device: String,
    pub backend: String,
}

/// Starts output on its own thread (cpal streams are not Send on every platform). The consumer
/// is created by `make_ring` once the device's rate and channel count are known.
pub fn start_output(
    shared: Arc<Shared>,
    prefer_null: bool,
    make_ring: impl FnOnce(u32, usize) -> AudioConsumer + Send + 'static,
) -> OutputInfo {
    let (tx, rx) = std::sync::mpsc::channel::<OutputInfo>();
    std::thread::Builder::new()
        .name("tekaudio-output".into())
        .spawn(move || {
            let mut make_ring = Some(make_ring);
            #[cfg(feature = "output")]
            if !prefer_null {
                match cpal_stream(shared.clone(), &mut make_ring) {
                    Ok((stream, info)) => {
                        let _ = tx.send(info);
                        while !shared.stop.load(Ordering::Relaxed) && !shared.device_lost.load(Ordering::Relaxed) {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                        drop(stream);
                        return;
                    }
                    Err(_e) => {}
                }
            }
            let _ = prefer_null;
            // Null output: 48 kHz stereo, consumed in 10 ms steps at real-time pace.
            let (rate, ch) = (48_000u32, 2usize);
            let cons = (make_ring.take().expect("ring factory used once"))(rate, ch);
            let _ = tx.send(OutputInfo { rate, channels: ch, device: "Null output (no sound card)".into(), backend: "null".into() });
            let mut cb = CallbackState::new(cons, shared.clone(), rate, ch);
            let step = (rate / 100) as usize;
            let mut buf = vec![0f32; step * ch];
            let start = std::time::Instant::now();
            let mut done: u64 = 0;
            while !shared.stop.load(Ordering::Relaxed) {
                cb.fill(&mut buf);
                done += step as u64;
                let due = std::time::Duration::from_secs_f64(done as f64 / rate as f64);
                if let Some(wait) = due.checked_sub(start.elapsed()) {
                    std::thread::sleep(wait);
                }
            }
        })
        .expect("spawn output thread");
    rx.recv().unwrap_or(OutputInfo { rate: 48_000, channels: 2, device: "none".into(), backend: "none".into() })
}

#[cfg(feature = "output")]
fn cpal_stream(
    shared: Arc<Shared>,
    make_ring: &mut Option<impl FnOnce(u32, usize) -> AudioConsumer>,
) -> Result<(cpal::Stream, OutputInfo), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use cpal::SampleFormat;
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or("no default output device")?;
    let cfg = device.default_output_config().map_err(|e| e.to_string())?;
    let rate = cfg.sample_rate();
    let ch = cfg.channels() as usize;
    let fmt = cfg.sample_format();
    let config: cpal::StreamConfig = cfg.into();
    let config = config.clone();
    let cons = (make_ring.take().ok_or("ring already used")?)(rate, ch);
    let mut cb = CallbackState::new(cons, shared.clone(), rate, ch);
    let lost = shared.clone();
    let err_fn = move |_e: cpal::Error| {
        lost.device_lost.store(true, Ordering::Relaxed);
    };
    let mut scratch: Vec<f32> = vec![0.0; 1 << 16];
    let stream = match fmt {
        SampleFormat::F32 => device.build_output_stream(config, move |out: &mut [f32], _| cb.fill(out), err_fn, None),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |out: &mut [i16], _| {
                let n = out.len().min(scratch.len());
                cb.fill(&mut scratch[..n]);
                for (o, s) in out.iter_mut().zip(&scratch[..n]) {
                    *o = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_output_stream(
            config,
            move |out: &mut [i32], _| {
                let n = out.len().min(scratch.len());
                cb.fill(&mut scratch[..n]);
                for (o, s) in out.iter_mut().zip(&scratch[..n]) {
                    *o = (s.clamp(-1.0, 1.0) as f64 * 2147483647.0) as i32;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |out: &mut [u16], _| {
                let n = out.len().min(scratch.len());
                cb.fill(&mut scratch[..n]);
                for (o, s) in out.iter_mut().zip(&scratch[..n]) {
                    *o = ((s.clamp(-1.0, 1.0) * 32767.0) as i32 + 32768) as u16;
                }
            },
            err_fn,
            None,
        ),
        other => return Err(format!("unsupported device sample format {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    let info = OutputInfo { rate, channels: ch, device: device_name(&device), backend: format!("{:?} shared", host.id()) };
    Ok((stream, info))
}
