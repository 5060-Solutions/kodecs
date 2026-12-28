use crate::api::{self, EncodeError, Plan, State};
use std::{fmt, ops::RangeInclusive};

impl fmt::Display for EncodeError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self {
			Self::Rate => "AAC encoding needs a standard sample rate from 8000 to 96000 Hz",
			Self::Channels => "AAC encoding has no such channel layout",
			Self::Bitrate => "AAC bitrate out of range for the sample rate and channel layout",
			Self::Sample => "AAC input has a sample that is not finite or far beyond full scale",
			Self::Size => "AAC encoder buffer has the wrong size or channel count",
		})
	}
}
impl std::error::Error for EncodeError {}

/// The speakers of the input, and the order of its channels, which is that of WAVE files and FFmpeg.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelLayout {
	/// Front center.
	Mono,
	/// Front left and right.
	Stereo,
	/// 3.0: front left, right and center.
	Surround30,
	/// 4.0: front left, right and center, and back center. This is not quad, which AAC has no
	/// `channelConfiguration` for.
	Surround40,
	/// 5.0: front left, right and center, and surround left and right.
	Surround50,
	/// 5.1: front left, right and center, LFE, and surround left and right.
	Surround51,
	/// 7.1: front left, right and center, LFE, back left and right, and side left and right.
	Surround71,
}

impl ChannelLayout {
	/// How many channels it has, with the LFE.
	pub const fn channels(self) -> usize {
		match self {
			Self::Mono => 1,
			Self::Stereo => 2,
			Self::Surround30 => 3,
			Self::Surround40 => 4,
			Self::Surround50 => 5,
			Self::Surround51 => 6,
			Self::Surround71 => 8,
		}
	}

	/// The `channelConfiguration` of ISO/IEC 14496-3. That of 7.1 is 12, as 7 has its extra pair
	/// between the front speakers and not at the sides.
	const fn configuration(self) -> u8 {
		match self {
			Self::Surround71 => 12,
			_ => self.channels() as u8,
		}
	}
}

/// The only layout here with so many channels. There is none with seven: 6.1 can't be encoded.
impl TryFrom<usize> for ChannelLayout {
	type Error = EncodeError;

	fn try_from(channels: usize) -> Result<Self, EncodeError> {
		Ok(match channels {
			1 => Self::Mono,
			2 => Self::Stereo,
			3 => Self::Surround30,
			4 => Self::Surround40,
			5 => Self::Surround50,
			6 => Self::Surround51,
			8 => Self::Surround71,
			_ => return Err(EncodeError::Channels),
		})
	}
}

/// An AAC-LC encoder. Construction allocates all that it needs. Each call takes one frame and
/// gives one raw access unit, which decodes to the frame before it.
pub struct Encoder {
	plan: Plan,
	rate: u32,
	layout: ChannelLayout,
	state: Box<State>,
}

impl Encoder {
	/// Samples per channel in each frame.
	pub const FRAME_LEN: usize = 1024;

	/// Samples per channel that a decoder gives before the first one of the input. Skip these,
	/// and encode one more frame at the end, of zeros, to get the last one out.
	pub const PRIMING: usize = 1024;

	/// Bits per second for all channels together. [`bitrates`](Self::bitrates) has the range.
	pub fn new(rate: u32, layout: ChannelLayout, bitrate: u32) -> Result<Self, EncodeError> {
		Ok(Self {
			plan: api::plan(rate, layout.configuration(), bitrate)?,
			rate,
			layout,
			state: Box::new(State::new()),
		})
	}

	/// The bitrates that [`new`](Self::new) and [`set_bitrate`](Self::set_bitrate) take. The
	/// lowest is enough for silence, and the highest is 6144 bits a frame for each channel but
	/// the LFE, which is all that a decoder has to buffer.
	pub fn bitrates(rate: u32, layout: ChannelLayout) -> Result<RangeInclusive<u32>, EncodeError> {
		let (least, most) = api::bitrates(rate, layout.configuration())?;
		Ok(least..=most)
	}

	/// The `AudioSpecificConfig`, which [`Decoder::new`](crate::Decoder::new) takes. It stays the
	/// same for the whole stream. The last three bytes are the extension that rules out SBR, as
	/// decoders may otherwise expect it at 24 kHz and below, and double the rate.
	pub fn config(&self) -> [u8; 5] {
		let [first, second] = self.plan.config();
		[first, second, 0x56, 0xe5, 0]
	}

	/// Input sample rate in Hz.
	pub fn sample_rate(&self) -> u32 {
		self.rate
	}

	/// Speaker order of the input samples.
	pub fn layout(&self) -> ChannelLayout {
		self.layout
	}

	/// Current target bitrate in bits per second across all channels.
	pub fn bitrate(&self) -> u32 {
		self.plan.bitrate()
	}

	/// Changes the bitrate, and the bandwidth with it, from the next frame on. The stream goes on
	/// as it is. After an error, so does the old bitrate.
	pub fn set_bitrate(&mut self, bitrate: u32) -> Result<(), EncodeError> {
		self.plan = api::plan(self.rate, self.layout.configuration(), bitrate)?;
		Ok(())
	}

	/// No access unit is longer, at any bitrate.
	pub fn max_packet_len(&self) -> usize {
		self.plan.most_bytes()
	}

	/// Forgets the input so far, as for a new stream with the same settings.
	pub fn reset(&mut self) {
		*self.state = State::new();
	}

	/// Encodes one slice of [`FRAME_LEN`](Self::FRAME_LEN) samples per channel, in the order of
	/// the layout, into a buffer of at least [`max_packet_len`](Self::max_packet_len) bytes.
	/// Returns how many it wrote. After an error, the encoder is as it was.
	pub fn encode_planar(&mut self, planes: &[&[f32]], output: &mut [u8]) -> Result<usize, EncodeError> {
		if planes.len() != self.layout.channels() || planes.iter().any(|it| it.len() != Self::FRAME_LEN) {
			return Err(EncodeError::Size);
		}
		for (channel, samples) in planes.iter().enumerate() {
			api::load(&self.plan, &mut self.state, channel, samples, 0, 1)?;
		}
		api::encode(&self.plan, &mut self.state, output)
	}

	/// The same for samples that take turns between the channels.
	pub fn encode_interleaved(&mut self, samples: &[f32], output: &mut [u8]) -> Result<usize, EncodeError> {
		let channels = self.layout.channels();
		if samples.len() != channels * Self::FRAME_LEN {
			return Err(EncodeError::Size);
		}
		for channel in 0..channels {
			api::load(&self.plan, &mut self.state, channel, samples, channel, channels)?;
		}
		api::encode(&self.plan, &mut self.state, output)
	}
}
