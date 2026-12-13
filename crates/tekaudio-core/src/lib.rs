//! tekaudio-core: the TekTribe audio engine.
//!
//! Everything here works without a window and without a sound card, so the whole chain
//! (decode -> gapless trim -> resample -> ReplayGain -> EQ -> volume) is tested offline by
//! rendering to a WAV file ("null sink"). TekMusic and TekPod share it.

pub mod decode;
pub mod eq;
pub mod loudness;
pub mod mp4gapless;
pub mod pipeline;
pub mod player;
pub mod resample;
pub mod ring;
pub mod wav;
pub mod output;
#[cfg(feature = "selftest")]
pub mod fixtures;

pub use decode::{probe, AudioInfo, DecodeError, Decoder, Trim};
pub use eq::{EqSettings, Equalizer, EQ_BANDS_HZ, EQ_PRESETS};
pub use loudness::{GainInfo, LoudnessResult, RgMode, RgSettings};
pub use pipeline::{Boundary, Pipeline, Source};
pub use player::{Player, PlayerEvent, PlayerStatus};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
