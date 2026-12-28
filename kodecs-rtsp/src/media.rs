//! Map the generated receiver's buffers to shared byte slices and attach the caller's clock.
use crate::{Codec, Error, Stream, api};
use bytes::Bytes;

/// One RTCP sender report in the same stream-relative timeline as [`Frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SenderReport {
	/// Raw NTP Q32.32 seconds, including zero for senders without a clock.
	pub ntp: u64,
	/// Signed ticks since the first selected RTP packet.
	pub timestamp: i64,
}

fn sender_report(value: api::Report) -> SenderReport {
	SenderReport {
		ntp: value.ntp,
		timestamp: value.timestamp,
	}
}

/// A parameter set carried in-band, excluding the Annex-B start code.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParameterSet {
	Vps(Bytes),
	Sps(Bytes),
	Pps(Bytes),
}

/// A whole video access unit, raw AAC access unit or Opus packet.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Frame<T> {
	pub data: Bytes,
	/// Signed ticks since the first selected RTP packet, in [`Stream::clock_rate`].
	pub timestamp: i64,
	/// Caller time of this frame’s last media packet, even when the marker was omitted.
	pub received: T,
	/// Missing sequence numbers since the previous output, including losses
	/// that caused incomplete access units to be discarded.
	pub loss: u64,
	/// IDR or immediate recovery for AVC, BLA/IDR/CRA for HEVC. True for independent audio packets.
	pub random_access: bool,
	/// Audio duration in RTP ticks. AAC configuration is in [`Codec::Aac`].
	pub samples: Option<u32>,
	/// In wire order, including repeats. These also remain in `data`. Apply
	/// them to the SDP parameter sets by their codec-specific identifiers.
	pub parameters: Vec<ParameterSet>,
}

/// One packet can complete several AAC units or delimit two consecutive video pictures.
#[derive(Debug)]
#[non_exhaustive]
pub struct Batch<T> {
	/// The latest pre-roll sender report, if the first RTP packet identified its sender.
	pub report: Option<SenderReport>,
	pub frames: Vec<Frame<T>>,
}

/// One receiver per [`crate::Event::Setup`]. Use the negotiated RTP and RTCP
/// channel numbers to dispatch [`crate::Event::Frame`] payloads. Discard on error.
pub struct Depacketizer<T> {
	last: Option<T>,
	core: api::Receiver,
}

impl<T: Copy> Depacketizer<T> {
	/// Limit each assembled frame, including Annex-B start codes, to `max_bytes`.
	/// Divide the caller's media memory budget across the active streams.
	pub fn new(stream: &Stream, max_bytes: usize) -> Result<Self, Error> {
		if max_bytes == 0 || max_bytes > isize::MAX as usize {
			return Err(Error::Limit);
		}
		let format = match &stream.codec {
			Codec::H264 { .. } => api::Format::Avc,
			Codec::H265 { .. } => api::Format::Hevc,
			Codec::Aac(config) => api::aac_format(&stream.fmtp, config, stream.clock_rate).ok_or(Error::Sdp)?,
			Codec::Opus { .. } => api::Format::Opus,
			Codec::Unsupported => return Err(Error::Sdp),
		};
		Ok(Self {
			last: None,
			core: api::Receiver::new(stream.payload_type, format, max_bytes),
		})
	}

	/// Number of RTP packets carrying other payload types, including other sources.
	pub fn ignored(&self) -> u64 {
		self.core.ignored()
	}

	/// Feed a complete RTP packet with the time the caller received it.
	pub fn rtp(&mut self, received: T, packet: &[u8]) -> Result<Batch<T>, Error> {
		let Some(output) = self.core.rtp(packet)? else {
			return Ok(Batch {
				report: None,
				frames: Vec::new(),
			});
		};
		let mut frames = Vec::new();
		if let Some(unit) = output.previous {
			frames.push(frame(unit, self.last.ok_or(Error::State)?));
		}
		self.last = Some(received);
		frames.extend(output.units.into_iter().map(|unit| frame(unit, received)));
		Ok(Batch {
			report: output.report.map(sender_report),
			frames,
		})
	}

	/// Feed an RTCP packet, possibly compound. Before the first RTP packet the
	/// latest sender report is held for [`Batch::report`].
	pub fn rtcp(&mut self, packet: &[u8]) -> Result<Vec<SenderReport>, Error> {
		Ok(self.core.rtcp(packet)?.into_iter().map(sender_report).collect())
	}
}

fn frame<T>(unit: api::Unit, received: T) -> Frame<T> {
	let data = Bytes::from(unit.data);
	let parameters = unit
		.parameters
		.into_iter()
		.map(|set| {
			let nal = data.slice(set.start..set.end);
			match set.kind {
				api::Kind::Vps => ParameterSet::Vps(nal),
				api::Kind::Sps => ParameterSet::Sps(nal),
				api::Kind::Pps => ParameterSet::Pps(nal),
			}
		})
		.collect();
	Frame {
		data,
		timestamp: unit.timestamp,
		received,
		loss: unit.loss,
		random_access: unit.random_access,
		samples: unit.samples,
		parameters,
	}
}
