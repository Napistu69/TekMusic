//! Streaming sample-rate conversion with rubato's synchronous FFT resampler.
//! Output length is exact: the resampler's start-up delay is dropped at the head and the tail is
//! flushed, so a 1.000 s file at 44.1 kHz becomes exactly 1.000 s at 48 kHz.

use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

const CHUNK: usize = 1024;

pub struct StreamResampler {
    rs: Fft<f32>,
    ch: usize,
    in_rate: u32,
    out_rate: u32,
    inbuf: Vec<f32>,
    outbuf: Vec<f32>,
    to_drop: usize,
    total_in: u64,
    total_out: u64,
}

impl StreamResampler {
    pub fn new(in_rate: u32, out_rate: u32, channels: usize) -> Result<Self, String> {
        let rs = Fft::<f32>::new(in_rate as usize, out_rate as usize, CHUNK, channels, FixedSync::Input).map_err(|e| e.to_string())?;
        let to_drop = rs.output_delay();
        let outbuf = vec![0f32; rs.output_frames_max() * channels];
        Ok(Self { rs, ch: channels, in_rate, out_rate, inbuf: Vec::with_capacity(CHUNK * channels * 2), outbuf, to_drop, total_in: 0, total_out: 0 })
    }

    pub fn rates(&self) -> (u32, u32) {
        (self.in_rate, self.out_rate)
    }

    fn expected_out(&self) -> u64 {
        (self.total_in as u128 * self.out_rate as u128).div_ceil(self.in_rate as u128) as u64
    }

    fn run_chunk(&mut self, partial: Option<usize>, out: &mut Vec<f32>) -> Result<(), String> {
        let need = self.rs.input_frames_next();
        if self.inbuf.len() < need * self.ch {
            self.inbuf.resize(need * self.ch, 0.0);
        }
        let input = InterleavedSlice::new(&self.inbuf[..need * self.ch], self.ch, need).map_err(|e| e.to_string())?;
        let out_frames = self.rs.output_frames_max();
        let mut output = InterleavedSlice::new_mut(&mut self.outbuf[..out_frames * self.ch], self.ch, out_frames).map_err(|e| e.to_string())?;
        let idx = partial.map(|p| Indexing::new().partial_len(p));
        let (_read, written) = self.rs.process_into_buffer(&input, &mut output, idx.as_ref()).map_err(|e| e.to_string())?;
        let drop = self.to_drop.min(written);
        self.to_drop -= drop;
        let expected = self.expected_out();
        let keep = ((written - drop) as u64).min(expected.saturating_sub(self.total_out)) as usize;
        out.extend_from_slice(&self.outbuf[drop * self.ch..(drop + keep) * self.ch]);
        self.total_out += keep as u64;
        self.inbuf.drain(..need.min(self.inbuf.len() / self.ch) * self.ch);
        Ok(())
    }

    /// Adds interleaved input; appends whatever output is ready.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) -> Result<(), String> {
        self.inbuf.extend_from_slice(input);
        self.total_in += (input.len() / self.ch) as u64;
        while self.inbuf.len() / self.ch >= self.rs.input_frames_next() {
            self.run_chunk(None, out)?;
        }
        Ok(())
    }

    /// End of input: flushes the tail so the output length matches the input duration exactly.
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), String> {
        let mut guard = 0;
        while self.total_out < self.expected_out() && guard < 64 {
            let have = self.inbuf.len() / self.ch;
            self.inbuf.truncate(have * self.ch);
            self.run_chunk(Some(have.min(self.rs.input_frames_next())), out)?;
            self.inbuf.clear();
            guard += 1;
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        self.rs.reset();
        self.inbuf.clear();
        self.to_drop = self.rs.output_delay();
        self.total_in = 0;
        self.total_out = 0;
    }
}
