#![doc = include_str!("../README.md")]
#![warn(missing_docs)]
#![expect(
	clippy::allow_attributes,
	clippy::allow_attributes_without_reason,
	reason = "mir2rs generates its own lint attributes"
)]

include!(concat!(env!("OUT_DIR"), "/generated/private.rs"));

mod dsp;
pub use dsp::{
	Agc2, AudioProcessor, BandSplitter, Error, FrameRate, Limiter, NoiseSuppressor, Resampler, Stream, Telemetry,
};

#[cfg(test)]
mod test;
