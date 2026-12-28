use crate::{Error, Signal, api};

/// The speaker group a channel belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Position {
	/// Front speakers, including the center.
	Front,
	/// Side speakers.
	Side,
	/// Back speakers, including the back center.
	Back,
	/// Low-frequency effects.
	Lfe,
}

/// How a channel is coded in the AAC core.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
	/// A single-channel or low-frequency effects element.
	Single(Position),
	/// One member of a channel pair, in left then right order.
	Pair(Position),
}

/// The core channels in MPEG element order, before parametric stereo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layout {
	channels: [Channel; 8],
	len: u8,
}

impl Layout {
	/// One entry per core channel. A pair contributes two consecutive entries.
	pub fn channels(&self) -> &[Channel] {
		&self.channels[..usize::from(self.len)]
	}

	fn new(layout: api::Layout) -> Self {
		use Position::{Back, Front, Lfe, Side};

		let mut channels = [Channel::Single(Front); 8];
		let mut len = 0;
		for (position, count) in [
			(Front, layout.front),
			(Side, layout.side),
			(Back, layout.back),
			(Lfe, layout.lfe),
		] {
			for i in 0..count {
				let paired = if layout.number == 0 {
					// A program config stores a CPE tag followed by a continuation byte.
					matches!(layout.tags.to_le_bytes()[len] & 0xf0, 0x10 | 0x80)
				} else {
					// ISO/IEC 14496-3 table 1.19 puts a lone center before front pairs
					// and a lone back center after back pairs.
					match position {
						Front => i != 0 || count == 2,
						Side => true,
						Back => i < count / 2 * 2,
						Lfe => false,
					}
				};
				channels[len] = if paired {
					Channel::Pair(position)
				} else {
					Channel::Single(position)
				};
				len += 1;
			}
		}
		Self {
			channels,
			len: len as u8,
		}
	}
}

/// The decoder's fixed output format and the AAC core that supplies it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Config {
	/// Sample rate of the AAC-LC core in Hz.
	pub core_rate: u32,
	/// Output sample rate in Hz, including SBR upsampling.
	pub rate: u32,
	/// Output channel count, including any stereo reconstructed from mono.
	pub channels: u8,
	/// Spectral band replication signalling.
	pub sbr: Signal,
	/// Parametric stereo signalling.
	pub ps: Signal,
	/// Core channels before parametric stereo expands a mono signal.
	pub layout: Layout,
}

impl Config {
	pub(crate) fn new(config: api::Config) -> Self {
		Self {
			core_rate: config.core_rate,
			rate: config.rate,
			channels: config.channels,
			sbr: config.sbr,
			ps: config.ps,
			layout: Layout::new(config.layout),
		}
	}
}

/// Read the output format from an MPEG-4 AudioSpecificConfig.
pub fn parse_config(asc: &[u8]) -> Result<Config, Error> {
	api::parse_config(asc).map(Config::new)
}

/// The header of an AAC-LC ADTS frame.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Header {
	/// Sample rate of the core in Hz.
	pub core_rate: u32,
	/// Channel configuration index, zero for a program config element.
	pub channels: u8,
	/// Bytes before the first block, including any header checksum.
	pub header_bytes: u8,
	/// Byte length of the entire frame, including this header.
	pub frame_bytes: u16,
	/// Number of raw data blocks in the frame, from one to four.
	pub blocks: u8,
}

impl Header {
	/// Resolve a numbered layout. For a program config element use [`crate::Decoder::from_adts`].
	pub fn config(self) -> Result<Config, Error> {
		api::Header {
			core_rate: self.core_rate,
			channels: self.channels,
			header_bytes: self.header_bytes,
			frame_bytes: self.frame_bytes,
			blocks: self.blocks,
		}
		.config()
		.map(Config::new)
	}
}

/// Read an ADTS header from a prefix without requiring the rest of the frame.
pub fn parse_adts(data: &[u8]) -> Result<Header, Error> {
	let header = api::parse_adts(data)?;
	Ok(Header {
		core_rate: header.core_rate,
		channels: header.channels,
		header_bytes: header.header_bytes,
		frame_bytes: header.frame_bytes,
		blocks: header.blocks,
	})
}
