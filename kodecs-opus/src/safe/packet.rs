//! Reading Opus packets (RFC 6716 §3) without decoding them.
//!
//! ```
//! use kodecs_opus::packet::{frame_sizes, samples_per_frame};
//!
//! let packet = [0xf9]; // Two equal-sized 20 ms frames, both empty.
//! let frames = frame_sizes(&packet)?;
//! assert_eq!(frames, [0, 0]);
//! let samples = samples_per_frame(&packet, 48_000).unwrap() * frames.len();
//! assert_eq!(samples, 1920);
//! # Ok::<(), kodecs_opus::Error>(())
//! ```

// Copyright (c) 2011 Xiph.Org Foundation and Skype Limited, 2024 Arm Limited.

use super::Error;
pub(super) use super::config::{Bandwidth, Mode, SampleRate};
use crate::api as generated;

/// Samples per channel in each of `packet`'s frames at `sample_rate`, read from its
/// TOC byte, or `None` for an empty packet or a rate Opus does not code (8, 12, 16,
/// 24, or 48 kHz).
pub fn samples_per_frame(packet: &[u8], sample_rate: u32) -> Option<usize> {
	let rate = SampleRate::try_from(sample_rate).ok()?;
	Some(Toc::new(*packet.first()?).samples_per_frame(rate))
}

/// Whether the first frame of a single-stream packet advertises redundant SILK
/// audio (RFC 6716 §4.2.3). For multistream, call [`super::Decoder::decode_fec`]
/// directly so each stream can recover independently.
pub fn has_lbrr(packet: &[u8]) -> Result<bool, Error> {
	generated::has_lbrr(packet).ok_or(Error::InvalidPacket)
}

/// The coded size in bytes of each of `packet`'s frames, its padding parsed off.
pub fn frame_sizes(packet: &[u8]) -> Result<Vec<usize>, Error> {
	Ok(Packet::parse(packet)?.frames().map(<[u8]>::len).collect())
}

/// RFC 6716 limits a packet to 120 ms, or 48 frames of 2.5 ms.
const MAX_FRAMES: usize = 48;

/// The table-of-contents byte that opens each elementary Opus stream packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Toc(u8);

impl Toc {
	pub(super) const fn new(byte: u8) -> Self {
		Self(byte)
	}
	pub(super) fn mode(self) -> Mode {
		generated::mode(self.0)
	}
	pub(super) fn bandwidth(self) -> Bandwidth {
		generated::bandwidth(self.0)
	}
	pub(super) fn channels(self) -> usize {
		generated::channels(self.0)
	}
	pub(super) fn samples_per_frame(self, rate: SampleRate) -> usize {
		generated::samples_per_frame(self.0, rate)
	}
}

/// An elementary packet with validated framing and borrowed payload.
#[derive(Debug)]
pub(super) struct Packet<'a> {
	toc: Toc,
	packet_bytes: usize,
	payload: &'a [u8],
	sizes: [u16; MAX_FRAMES],
	count: usize,
}

impl<'a> Packet<'a> {
	/// Parse a packet whose end is given by the end of the input.
	pub(super) fn parse(data: &'a [u8]) -> Result<Self, Error> {
		Self::parse_inner(data, false)
	}

	/// Parse one self-delimited packet at the start of a multistream packet.
	pub(crate) fn parse_self_delimited(data: &'a [u8]) -> Result<Self, Error> {
		Self::parse_inner(data, true)
	}

	fn parse_inner(data: &'a [u8], self_delimited: bool) -> Result<Self, Error> {
		let layout = generated::parse(data, self_delimited).ok_or(Error::InvalidPacket)?;
		let count = layout.count;
		let payload = data.get(layout.start..layout.end).ok_or(Error::InvalidPacket)?;
		Ok(Self {
			toc: Toc::new(layout.toc),
			packet_bytes: layout.consumed,
			payload,
			sizes: layout.sizes,
			count,
		})
	}

	/// The packet's TOC.
	pub(super) const fn toc(&self) -> Toc {
		self.toc
	}

	/// Total samples per channel in the packet at the chosen output rate.
	pub(super) fn samples(&self, rate: SampleRate) -> usize {
		self.count * self.toc.samples_per_frame(rate)
	}

	/// The bytes consumed by this elementary packet in a multistream packet.
	pub(super) const fn packet_bytes(&self) -> usize {
		self.packet_bytes
	}

	/// The encoded frames in wire order, which can include empty frames.
	pub(super) fn frames(&self) -> impl ExactSizeIterator<Item = &'a [u8]> + '_ {
		let mut payload = self.payload;
		self.sizes[..self.count].iter().map(move |&size| {
			let (frame, rest) = payload.split_at(usize::from(size));
			payload = rest;
			frame
		})
	}
}

#[cfg(test)]
mod test;
