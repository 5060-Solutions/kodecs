use super::Control;
use crate::api::{self, SilkError};
use crate::safe::{Error, heap_array, range};

/// A SILK decoder for up to two channels.
#[derive(Clone)]
pub(crate) struct Decoder(Box<[api::SilkDecoder; 1]>);

impl Decoder {
	/// A decoder that has decoded nothing yet.
	pub(crate) fn new() -> Result<Self, Error> {
		Ok(Self(heap_array(api::silk_decoder)?))
	}

	/// Forget all history, keeping the channel counts.
	pub(crate) fn reset(&mut self) {
		self.0[0].reset();
	}

	/// Decode one 10 or 20 ms frame of the packet `range` reads, or conceal one if `range`
	/// is `None`, into `out`, interleaved by `control.api_channels`, returning the samples
	/// per channel written.
	///
	/// `new_packet` marks the first frame of a packet.
	pub(crate) fn decode(
		&mut self,
		control: &Control,
		new_packet: bool,
		fec: bool,
		range: Option<&mut range::Decoder<'_>>,
		out: &mut [f32],
	) -> Result<usize, Error> {
		self.0[0]
			.decode(*control, new_packet, fec, range.map(|range| &mut range.0), out)
			.map_err(|error| match error {
				SilkError::BadArg => Error::BadArg,
				SilkError::BufferTooSmall => Error::BufferTooSmall,
			})
	}
}
