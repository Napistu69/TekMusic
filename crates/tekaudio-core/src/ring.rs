//! The lock-free single-producer / single-consumer ring between the engine thread and the
//! real-time output callback (rtrb). The callback never allocates, locks or touches the library.

use rtrb::{Consumer, Producer, RingBuffer};

pub type AudioProducer = Producer<f32>;
pub type AudioConsumer = Consumer<f32>;

/// A ring that holds `seconds` of audio.
pub fn audio_ring(rate: u32, channels: usize, seconds: f32) -> (AudioProducer, AudioConsumer) {
    let cap = ((rate as f32 * seconds) as usize).max(1024) * channels.max(1);
    RingBuffer::new(cap)
}

/// Writes as many whole frames as fit; returns samples written.
pub fn push_frames(p: &mut AudioProducer, data: &[f32], channels: usize) -> usize {
    let fit = (p.slots() / channels) * channels;
    let n = fit.min(data.len());
    if n == 0 {
        return 0;
    }
    let (done, _) = p.push_partial_slice(&data[..n]);
    done.len()
}

/// Reads up to out.len() samples; returns samples read (the caller fills the rest with silence).
pub fn pop_into(c: &mut AudioConsumer, out: &mut [f32]) -> usize {
    let (done, _) = c.pop_partial_slice(out);
    done.len()
}

/// Throws away everything buffered (used on seek / new track).
pub fn drain(c: &mut AudioConsumer) {
    let n = c.slots();
    if let Ok(chunk) = c.read_chunk(n) {
        chunk.commit_all();
    }
}
