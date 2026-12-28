//! The shell validates every plane before the first update to stream state.
#![forbid(unsafe_code)]

use crate::api;

#[cfg(test)]
mod test;

/// Invalid frames leave all planes and stream state untouched.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Error {
	/// The channel count must be one or two and match the configured stream.
	InvalidChannels,
	/// Each plane must contain exactly ten milliseconds of samples at its rate.
	InvalidFrameLength,
	/// Input contained NaN or infinity.
	NonFinite,
	/// A finite input would leave insufficient numerical headroom for filtering.
	OutOfRange,
}

impl std::fmt::Display for Error {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(match self {
			Self::InvalidChannels => "channel count must be one or two and match the configured stream",
			Self::InvalidFrameLength => "each plane must hold exactly ten milliseconds of samples",
			Self::NonFinite => "input contains NaN or infinity",
			Self::OutOfRange => "input is too large to filter without overflow",
		})
	}
}

impl std::error::Error for Error {}

/// Sample rate of one direction of an audio stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameRate {
	/// 16 kHz.
	Khz16,
	/// 32 kHz.
	Khz32,
	/// 48 kHz.
	Khz48,
}

impl FrameRate {
	/// Number of samples per plane per ten milliseconds.
	pub const fn frame_samples(self) -> usize {
		match self {
			Self::Khz16 => 160,
			Self::Khz32 => 320,
			Self::Khz48 => 480,
		}
	}

	/// Delay in full-rate samples of one analysis and synthesis pair.
	pub const fn bank_delay(self) -> usize {
		match self {
			Self::Khz16 => 0,
			Self::Khz32 => 126,
			Self::Khz48 => 189,
		}
	}
}

/// Resample one stream between 16 kHz and a higher rate, retaining FIR history.
#[derive(Clone)]
pub struct Resampler {
	input: FrameRate,
	output: FrameRate,
	history: [f32; 193],
}

impl Resampler {
	/// Downsample a channel at this rate to 16 kHz.
	pub const fn downsample(from: FrameRate) -> Self {
		Self {
			input: from,
			output: FrameRate::Khz16,
			history: [0.0; 193],
		}
	}

	/// Upsample a 16 kHz channel to this rate.
	pub const fn upsample(to: FrameRate) -> Self {
		Self {
			input: FrameRate::Khz16,
			output: to,
			history: [0.0; 193],
		}
	}

	/// Convert one ten-millisecond plane. At 16 kHz this is an identity operation.
	pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<(), Error> {
		validate(input, self.input.frame_samples(), true)?;
		length(output, self.output.frame_samples())?;
		let n = if self.output == FrameRate::Khz16 { 193 } else { 189 };
		assert!(api::resample(input, output, &mut self.history[..n]));
		Ok(())
	}
}

fn length(frame: &[f32], n: usize) -> Result<(), Error> {
	if frame.len() != n {
		return Err(Error::InvalidFrameLength);
	}
	Ok(())
}

fn validate(frame: &[f32], n: usize, filtering: bool) -> Result<(), Error> {
	length(frame, n)?;
	for sample in frame {
		if !sample.is_finite() {
			return Err(Error::NonFinite);
		}
		// Each DC blocker's absolute impulse sum is <2, each analysis
		// row's <4 and the summed synthesis rows' <3*3*4. Leave another
		// bit for rounding. The standalone limiter accepts all finite f32.
		if filtering && sample.abs() > f32::MAX / 2048.0 {
			return Err(Error::OutOfRange);
		}
	}
	Ok(())
}

fn count(channels: usize) -> Result<(), Error> {
	if !(1..=2).contains(&channels) {
		return Err(Error::InvalidChannels);
	}
	Ok(())
}

/// Streaming filter bank for one channel. Keep a separate instance for each
/// direction and channel. Bands are contiguous, 160 samples each, low first.
#[derive(Clone)]
pub struct BandSplitter {
	rate: FrameRate,
	analysis: [f32; 193],
	synthesis: [f32; 189],
}

impl BandSplitter {
	/// Start with silent history.
	pub const fn new(rate: FrameRate) -> Self {
		Self {
			rate,
			analysis: [0.0; 193],
			synthesis: [0.0; 189],
		}
	}

	/// Analyze a full-rate frame into all bands.
	pub fn split(&mut self, input: &[f32], bands: &mut [f32]) -> Result<(), Error> {
		let n = self.rate.frame_samples();
		length(bands, n)?;
		validate(input, n, true)?;
		assert!(api::analyze(input, bands, &mut self.analysis, false));
		Ok(())
	}

	/// Reconstruct one full-rate frame from all bands.
	pub fn synthesize(&mut self, bands: &[f32], output: &mut [f32]) -> Result<(), Error> {
		let n = self.rate.frame_samples();
		length(output, n)?;
		validate(bands, n, true)?;
		assert!(api::synthesize(bands, output, &mut self.synthesis));
		Ok(())
	}
}

/// Linked mono/stereo soft-knee limiter. Every plane is delayed by one
/// millisecond. Feed a silent frame to drain the final samples.
#[derive(Clone)]
pub struct Limiter {
	rate: FrameRate,
	channels: usize,
	state: [f32; 98],
}

impl Limiter {
	/// Start with silence and unity gain.
	pub fn new(rate: FrameRate, channels: usize) -> Result<Self, Error> {
		count(channels)?;
		let mut state = [0.0; 98];
		state[96..].fill(1.0);
		Ok(Self { rate, channels, state })
	}

	fn validate(&self, planes: &[&mut [f32]], filtering: bool) -> Result<(), Error> {
		if planes.len() != self.channels {
			return Err(Error::InvalidChannels);
		}
		for plane in planes {
			validate(plane, self.rate.frame_samples(), filtering)?;
		}
		Ok(())
	}

	/// Limit one frame in place. Reports whether this input crossed the knee
	/// on either channel, independently of gain recovery from earlier frames.
	pub fn process(&mut self, planes: &mut [&mut [f32]]) -> Result<bool, Error> {
		self.validate(planes, false)?;
		Ok(self.apply(planes))
	}

	fn apply(&mut self, planes: &mut [&mut [f32]]) -> bool {
		let (left, rest) = planes.split_first_mut().unwrap();
		let mut silence = [0.0; 480];
		let right = rest.first_mut().map_or(&mut silence[..left.len()], |x| &mut **x);
		let block = self.rate.frame_samples() / 10;
		let mut saturated = false;
		for (l, r) in left.chunks_exact_mut(block).zip(right.chunks_exact_mut(block)) {
			saturated |= api::limit(l, r, &mut self.state);
		}
		saturated
	}
}

/// Live capture measurements. Echo metrics remain zero until AEC3 is enabled.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Telemetry {
	/// Echo return loss enhancement in decibels.
	pub erle_db: f32,
	/// Estimated render-to-capture delay in milliseconds.
	pub delay_ms: f32,
	/// Echo return loss in decibels.
	pub echo_return_loss_db: f32,
	/// Either channel crossed the limiter knee in the last capture frame.
	pub saturated: bool,
}

/// Format of one direction of an [`AudioProcessor`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub struct Stream {
	/// Sample rate of every plane.
	pub rate: FrameRate,
	/// Number of planes, one or two.
	pub channels: usize,
}

impl Stream {
	/// Describe one direction. [`AudioProcessor::new`] checks the channel count.
	pub const fn new(rate: FrameRate, channels: usize) -> Self {
		Self { rate, channels }
	}
}

/// Independent render and capture histories for caller-owned planar audio.
/// The two directions share neither a rate nor a channel layout.
#[derive(Clone)]
pub struct AudioProcessor {
	render: Stream,
	render_banks: [BandSplitter; 2],
	capture_banks: [BandSplitter; 2],
	limiter: Limiter,
	telemetry: Telemetry,
}

impl AudioProcessor {
	/// Configure each direction for one or two planes at its own rate.
	pub fn new(render: Stream, capture: Stream) -> Result<Self, Error> {
		count(render.channels)?;
		Ok(Self {
			render,
			render_banks: std::array::from_fn(|_| BandSplitter::new(render.rate)),
			capture_banks: std::array::from_fn(|_| BandSplitter::new(capture.rate)),
			limiter: Limiter::new(capture.rate, capture.channels)?,
			telemetry: Telemetry::default(),
		})
	}

	/// Split each unfiltered render reference into contiguous 16 kHz bands.
	/// Every plane holds ten milliseconds at the render rate, and each output
	/// plane has the same length as its input.
	pub fn process_render(&mut self, input: &[&[f32]], bands: &mut [&mut [f32]]) -> Result<(), Error> {
		if input.len() != self.render.channels || bands.len() != input.len() {
			return Err(Error::InvalidChannels);
		}
		let n = self.render.rate.frame_samples();
		for (plane, dest) in input.iter().zip(bands.iter()) {
			validate(plane, n, true)?;
			length(dest, n)?;
		}
		for ((plane, dest), bank) in input.iter().zip(bands).zip(&mut self.render_banks) {
			assert!(api::analyze(plane, dest, &mut bank.analysis, false));
		}
		Ok(())
	}

	/// Remove DC before band analysis, resynthesize and limit in place.
	pub fn process_capture(&mut self, planes: &mut [&mut [f32]]) -> Result<Telemetry, Error> {
		self.limiter.validate(planes, true)?;
		let mut scratch = [0.0; 480];
		for (plane, bank) in planes.iter_mut().zip(&mut self.capture_banks) {
			let bands = &mut scratch[..plane.len()];
			assert!(api::analyze(plane, bands, &mut bank.analysis, true));
			assert!(api::synthesize(bands, plane, &mut bank.synthesis));
		}
		self.telemetry.saturated = self.limiter.apply(planes);
		Ok(self.telemetry)
	}

	/// Last successful capture measurements.
	pub const fn telemetry(&self) -> Telemetry {
		self.telemetry
	}
}
