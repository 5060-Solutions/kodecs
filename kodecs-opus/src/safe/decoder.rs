//! The decoder, whose streams are in Rattle, behind their allocations.

use super::Error;
use crate::api::{self, DecodeError, OpusStream, SampleRate};

/// How a multistream packet's Opus streams map to output channels (RFC 7845 §5.1.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
	/// Opus streams in each packet.
	pub streams: u8,
	/// How many of those streams are stereo; they come first.
	pub coupled: u8,
	/// For each output channel, the decoded channel it takes: the left and right
	/// of each coupled stream, then each mono stream. 255 is silence.
	pub table: Vec<u8>,
}

impl Mapping {
	/// A mono or stereo stream (channel mapping family 0): one stream, coupled when stereo.
	pub fn family0(channels: u8) -> Result<Self, Error> {
		let Some((streams, coupled, table)) = api::family0(channels) else {
			return Err(Error::BadArg);
		};
		Ok(Self {
			streams,
			coupled,
			table: table[..usize::from(channels)].to_vec(),
		})
	}
}

/// An Opus decoder for any channel mapping, mono and stereo included.
///
/// ```
/// use kodecs_opus::{Decoder, Mapping};
/// let mapping = Mapping::family0(2)?;
/// let mut decoder = Decoder::new(48_000, &mapping)?;
/// decoder.set_gain(-3 * 256)?; // -3 dB in Q7.8.
/// let mut pcm = [0.0; 5760 * 2];
/// // Conceal just the missing 20 ms, even though the buffer holds 120 ms.
/// let samples = decoder.decode_float(&[], &mut pcm[..960 * 2])?;
/// assert_eq!(samples, 960);
/// # Ok::<(), kodecs_opus::Error>(())
/// ```
pub struct Decoder {
	rate: SampleRate,
	streams: Vec<OpusStream>,
	table: Vec<u8>,
	/// One stream's PCM, sized for the longest packet.
	scratch: Vec<f32>,
}

impl Decoder {
	/// Decode `mapping` to its channels at `sample_rate`, which is 8, 12, 16, 24, or 48 kHz.
	/// For mono or stereo, use `Mapping::family0(channels)?`. Returned counts are samples per
	/// channel, so use `&pcm[..count * channels]` for the interleaved output.
	pub fn new(sample_rate: u32, mapping: &Mapping) -> Result<Self, Error> {
		let rate = api::sample_rate(sample_rate).ok_or(Error::BadArg)?;
		let streams = usize::from(mapping.streams);
		let coupled = usize::from(mapping.coupled);
		if !api::valid_mapping(mapping.streams, mapping.coupled, &mapping.table) {
			return Err(Error::BadArg);
		}
		let mut decoders = Vec::new();
		decoders.try_reserve_exact(streams).map_err(|_| Error::AllocFail)?;
		for index in 0..streams {
			decoders.push(api::opus_stream(rate, index < coupled));
		}
		// One stream's samples of the longest packet, 120 ms, so no decode allocates.
		let mut scratch = Vec::new();
		let scratch_len = rate.hz() * 3 / 25 * if coupled > 0 { 2 } else { 1 };
		scratch.try_reserve_exact(scratch_len).map_err(|_| Error::AllocFail)?;
		scratch.resize(scratch_len, 0.0);
		Ok(Self {
			rate,
			streams: decoders,
			table: mapping.table.clone(),
			scratch,
		})
	}

	/// Scale the output by `gain` in Q7.8 dB (1/256 dB), as an OpusHead's output gain is.
	/// Resets keep it.
	pub fn set_gain(&mut self, gain: i16) -> Result<(), Error> {
		for stream in &mut self.streams {
			stream.set_gain(gain);
		}
		Ok(())
	}

	/// Decode `packet` into interleaved `pcm` without soft clipping, returning samples per channel.
	///
	/// An empty `packet` was lost: the decoder conceals as many samples per channel
	/// as `pcm` holds, a multiple of 2.5 ms, but at most 120 ms per call, so a longer
	/// gap takes several calls, each advancing by the count returned. Otherwise
	/// `pcm` must hold the whole packet, up to 120 ms.
	///
	/// `pcm` is room, not an exact size: samples past 120 ms, or short of one for every
	/// channel, stay untouched. [`Self::decode_fec`] instead rejects such a buffer.
	pub fn decode_float(&mut self, packet: &[u8], pcm: &mut [f32]) -> Result<usize, Error> {
		self.floats(packet, pcm, false)
	}

	/// Decode to interleaved signed 16-bit PCM, returning samples per channel.
	///
	/// Packet loss and buffer sizes follow [`Self::decode_float`]. Soft clipping
	/// carries across received packets until a reset or a received float decode.
	pub fn decode(&mut self, packet: &[u8], pcm: &mut [i16]) -> Result<usize, Error> {
		self.integers(packet, pcm, false)
	}

	/// Recover the missing interval immediately before `next_packet` into signed PCM.
	/// Size the output to the gap (a multiple of 2.5 ms, up to 120 ms). Earlier
	/// losses and unavailable redundancy use concealment. Decode the carrier normally next.
	/// Like libopus, a multistream decoder requires room for the whole carrier.
	/// Returns the number of samples written per channel.
	///
	/// Unlike [`Self::decode`], which takes any larger buffer and returns how much it
	/// filled, this returns [`Error::BadArg`] when `pcm` is longer than 120 ms or ends
	/// partway through a sample, even if `next_packet` is empty. Recovered audio goes at
	/// the end of `pcm`, right before the carrier, so filling only part of a missized
	/// buffer would put it at the wrong time.
	///
	/// ```
	/// use kodecs_opus::{Application, Decoder, Encoder, InbandFec, Mapping};
	///
	/// let mut sender = Encoder::new(48_000, 1, Application::Voip)?;
	/// sender.set_bitrate(32_000)?;
	/// sender.set_inband_fec(InbandFec::On);
	/// sender.set_packet_loss_perc(10)?;
	/// let mut packet = [0; 4000];
	/// // The first 20 ms packet is lost.
	/// sender.encode(&[0; 960], &mut packet)?;
	/// let len = sender.encode(&[0; 960], &mut packet)?;
	/// let next = &packet[..len];
	/// let mut receiver = Decoder::new(48_000, &Mapping::family0(1)?)?;
	/// let mut audio = [0; 1920];
	/// receiver.decode_fec(next, &mut audio[..960])?;
	/// receiver.decode(next, &mut audio[960..])?;
	/// # Ok::<(), kodecs_opus::Error>(())
	/// ```
	pub fn decode_fec(&mut self, next_packet: &[u8], pcm: &mut [i16]) -> Result<usize, Error> {
		self.integers(next_packet, pcm, true)
	}

	/// Recover a missing interval as interleaved floats. See [`Self::decode_fec`].
	pub fn decode_fec_float(&mut self, next_packet: &[u8], pcm: &mut [f32]) -> Result<usize, Error> {
		self.floats(next_packet, pcm, true)
	}

	fn floats(&mut self, packet: &[u8], pcm: &mut [f32], fec: bool) -> Result<usize, Error> {
		let Self {
			rate,
			streams,
			table,
			scratch,
		} = self;
		api::decode_floats(streams, *rate, table, scratch, packet, pcm, fec).map_err(error)
	}

	fn integers(&mut self, packet: &[u8], pcm: &mut [i16], fec: bool) -> Result<usize, Error> {
		let Self {
			rate,
			streams,
			table,
			scratch,
		} = self;
		api::decode_integers(streams, *rate, table, scratch, packet, pcm, fec).map_err(error)
	}

	/// The XOR of the streams' final ranges. For normal decoding this matches
	/// the encoder's `OPUS_GET_FINAL_RANGE`. A lost packet contributes zero.
	/// Like libopus, an FEC decode can report a nonzero range even when the
	/// carrier has no redundancy. Use [`super::packet::has_lbrr`] for inspection.
	pub fn final_range(&self) -> u32 {
		self.streams
			.iter()
			.fold(0, |range, stream| range ^ stream.final_range())
	}

	/// Forget all history, as if newly created, keeping the gain.
	pub fn reset(&mut self) -> Result<(), Error> {
		for stream in &mut self.streams {
			stream.reset();
		}
		Ok(())
	}
}

fn error(error: DecodeError) -> Error {
	match error {
		DecodeError::BadArg => Error::BadArg,
		DecodeError::BufferTooSmall => Error::BufferTooSmall,
		DecodeError::Internal => Error::Internal,
		DecodeError::InvalidPacket => Error::InvalidPacket,
	}
}

#[cfg(test)]
mod test;
