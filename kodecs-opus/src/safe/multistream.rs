//! Opus stream framing and channel layout, from libopus 1.6.1's multistream decoder.
//! Copyright (c) 2011 Xiph.Org Foundation and Gregory Maxwell.

use super::Error;
use super::decoder::Stream;
use super::packet::{Packet, SampleRate};
use super::{celt, math, soft_clip};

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
		match channels {
			1 => Ok(Self {
				streams: 1,
				coupled: 0,
				table: vec![0],
			}),
			2 => Ok(Self {
				streams: 1,
				coupled: 1,
				table: vec![0, 1],
			}),
			_ => Err(Error::BadArg),
		}
	}
}

/// Conversion runs after decoding the whole stream, before channel mapping.
/// Only received packets advance or clear soft clipping. A loss leaves it alone.
trait Sample: Default {
	fn received(pcm: &mut [f32], memory: &mut [f32]);
	fn convert(sample: f32) -> Self;
}

impl Sample for f32 {
	fn received(_: &mut [f32], memory: &mut [f32]) {
		memory.fill(0.0);
	}

	fn convert(sample: f32) -> Self {
		sample
	}
}

impl Sample for i16 {
	fn received(pcm: &mut [f32], memory: &mut [f32]) {
		soft_clip::apply(pcm, memory);
	}

	fn convert(sample: f32) -> Self {
		math::float2int((sample * 32768.0).clamp(-32768.0, 32767.0)) as i16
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
	streams: Vec<Stream>,
	table: Vec<u8>,
	/// One stream's PCM, sized for the longest packet.
	scratch: Vec<f32>,
}

impl Decoder {
	/// Decode `mapping` to its channels at `sample_rate`, which is 8, 12, 16, 24, or 48 kHz.
	/// For mono or stereo, use `Mapping::family0(channels)?`. Returned counts are samples per
	/// channel, so use `&pcm[..count * channels]` for the interleaved output.
	pub fn new(sample_rate: u32, mapping: &Mapping) -> Result<Self, Error> {
		let rate = SampleRate::try_from(sample_rate)?;
		let streams = usize::from(mapping.streams);
		let coupled = usize::from(mapping.coupled);
		let decoded_channels = streams + coupled;
		if !(1..=255).contains(&mapping.table.len())
			|| streams == 0
			|| coupled > streams
			|| decoded_channels > 255
			|| mapping
				.table
				.iter()
				.any(|&channel| channel != 255 && usize::from(channel) >= decoded_channels)
		{
			return Err(Error::BadArg);
		}
		let mut decoders = Vec::new();
		decoders.try_reserve_exact(streams).map_err(|_| Error::AllocFail)?;
		for index in 0..streams {
			decoders.push(Stream::new(rate, if index < coupled { 2 } else { 1 })?);
		}
		// One stream's samples of the longest packet, 120 ms, so no decode allocates.
		let mut scratch = Vec::new();
		let scratch_len = rate as usize * 3 / 25 * if coupled > 0 { 2 } else { 1 };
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
		let scale = if gain == 0 {
			1.0
		} else {
			celt::exp2(6.488_141e-4 * f32::from(gain))
		};
		for stream in &mut self.streams {
			stream.gain = scale;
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
		self.decode_packet(packet, pcm, false)
	}

	/// Decode to interleaved signed 16-bit PCM, returning samples per channel.
	///
	/// Packet loss and buffer sizes follow [`Self::decode_float`]. Soft clipping
	/// carries across received packets until a reset or a received float decode.
	pub fn decode(&mut self, packet: &[u8], pcm: &mut [i16]) -> Result<usize, Error> {
		self.decode_packet(packet, pcm, false)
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
		self.decode_packet(next_packet, pcm, true)
	}

	/// Recover a missing interval as interleaved floats. See [`Self::decode_fec`].
	pub fn decode_fec_float(&mut self, next_packet: &[u8], pcm: &mut [f32]) -> Result<usize, Error> {
		self.decode_packet(next_packet, pcm, true)
	}

	fn decode_packet<T: Sample>(&mut self, packet: &[u8], pcm: &mut [T], fec: bool) -> Result<usize, Error> {
		let channels = self.table.len();
		let capacity = pcm.len() / channels;
		i32::try_from(packet.len()).map_err(|_| Error::BadArg)?;
		i32::try_from(capacity).map_err(|_| Error::BadArg)?;
		let rate = self.rate as usize;
		let capacity = capacity.min(rate * 3 / 25);
		if capacity == 0 {
			return Err(Error::BadArg);
		}

		// `decode` has always clamped a loss to 120 ms and ignored a partial sample, which callers
		// rely on to pass a whole buffer. `decode_fec` aligns recovery to the end of `pcm`, so
		// its length must be exactly the gap.
		if fec
			&& (!pcm.len().is_multiple_of(channels)
				|| pcm.len() / channels > rate * 3 / 25
				|| !capacity.is_multiple_of(rate / 400))
		{
			return Err(Error::BadArg);
		}
		if packet.is_empty() {
			if !capacity.is_multiple_of(rate / 400) {
				return Err(Error::BadArg);
			}
			return self.decode_streams((0..self.streams.len()).map(|_| Ok(None)), capacity, pcm, false);
		}
		if self.streams.len() == 1 {
			let parsed = Packet::parse(packet)?;
			let samples = parsed.samples(self.rate);
			if !fec && samples > capacity {
				return Err(Error::BufferTooSmall);
			}
			return self.decode_streams(
				std::iter::once(Ok(Some(parsed))),
				if fec { capacity } else { samples },
				pcm,
				fec,
			);
		}

		// Validate every elementary packet and their common duration before decoding any, then
		// parse them again to decode, which costs less than keeping them.
		let mut samples = 0;
		for (index, parsed) in elementary(packet, self.streams.len()).enumerate() {
			let duration = parsed?.samples(self.rate);
			if index != 0 && duration != samples {
				return Err(Error::InvalidPacket);
			}
			samples = duration;
		}
		if samples > capacity {
			return Err(Error::BufferTooSmall);
		}
		self.decode_streams(
			elementary(packet, self.streams.len()).map(|parsed| parsed.map(Some)),
			if fec { capacity } else { samples },
			pcm,
			fec,
		)
	}

	/// Decode each stream's packet, or conceal it when `None`, into its channels of `pcm`.
	fn decode_streams<'a, T: Sample>(
		&mut self,
		packets: impl Iterator<Item = Result<Option<Packet<'a>>, Error>>,
		samples: usize,
		pcm: &mut [T],
		fec: bool,
	) -> Result<usize, Error> {
		let channels = self.table.len();
		let pcm = &mut pcm[..samples * channels];
		let mut first = 0;
		for (stream, packet) in self.streams.iter_mut().zip(packets) {
			let end = first + stream.channels;
			let scratch = &mut self.scratch[..samples * stream.channels];
			let packet = packet?;
			stream.decode(packet.as_ref(), scratch, fec)?;
			if packet.is_some() && !fec {
				T::received(scratch, &mut stream.clip_memory[..stream.channels]);
			}
			for (channel, &source) in self.table.iter().enumerate() {
				let source = usize::from(source);
				if (first..end).contains(&source) {
					let source = source - first;
					for (out, input) in pcm
						.chunks_exact_mut(channels)
						.zip(scratch.chunks_exact(stream.channels))
					{
						out[channel] = T::convert(input[source]);
					}
				}
			}
			first = end;
		}
		for (channel, &source) in self.table.iter().enumerate() {
			if source == 255 {
				for out in pcm.chunks_exact_mut(channels) {
					out[channel] = T::default();
				}
			}
		}
		Ok(samples)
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

/// The `streams` elementary packets of a multistream `packet`: each self-delimited but the last.
fn elementary(packet: &[u8], streams: usize) -> impl Iterator<Item = Result<Packet<'_>, Error>> {
	let mut rest = packet;
	(0..streams).map(move |index| {
		let parsed = if index + 1 == streams {
			Packet::parse(rest)?
		} else {
			Packet::parse_self_delimited(rest)?
		};
		rest = &rest[parsed.packet_bytes()..];
		Ok(parsed)
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rejects_bad_arguments() {
		assert_eq!(Mapping::family0(3).err(), Some(Error::BadArg));
		// More coupled streams than streams.
		let mapping = Mapping {
			streams: 1,
			coupled: 2,
			table: vec![0, 1],
		};
		assert_eq!(Decoder::new(48_000, &mapping).err(), Some(Error::BadArg));

		let mut decoder = Decoder::new(48_000, &Mapping::family0(2).unwrap()).unwrap();
		assert_eq!(
			decoder.decode_float(&[0xff; 3], &mut [0.0; 5760 * 2]),
			Err(Error::InvalidPacket)
		);
		// A loss conceals as much as `pcm` holds, up to 120 ms.
		let mut long = [0.0f32; 9600 * 2];
		assert_eq!(decoder.decode_float(&[], &mut long).unwrap(), 5760);
	}
}
