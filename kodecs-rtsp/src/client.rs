//! Adapt the generated driver to Rust's time, byte and credential types.
use crate::{
	Credentials,
	api::{self, Driver, Request, Signal},
};
use base64::{
	Engine as _,
	engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use bytes::Bytes;
use std::{
	fmt::{self, Write},
	time::Duration,
};

pub use crate::api::Error;

/// Shows only a URL's scheme and authority, hiding path and query credentials.
struct Redact<'a>(&'a str);

impl fmt::Debug for Redact<'_> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		let Some((scheme, rest)) = self.0.split_once("://") else {
			return f.write_str("\"[redacted]\"");
		};
		let authority = rest
			.split_once(['/', '?', '#'])
			.map_or(rest, |(authority, _)| authority);
		let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
		write!(f, "{:?}", format!("{scheme}://{authority}/[redacted]"))
	}
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Status(code) => write!(f, "RTSP server returned {code}"),
			Self::Header => f.write_str("malformed RTSP response"),
			Self::Sequence => f.write_str("unexpected RTSP response sequence"),
			Self::Session => f.write_str("invalid RTSP session identifier or timeout"),
			Self::Transport => f.write_str("expected interleaved RTP/AVP/TCP transport"),
			Self::Channel => f.write_str("invalid interleaved channel or frame"),
			Self::Url => f.write_str("invalid RTSP URL"),
			Self::Sdp => f.write_str("invalid SDP description"),
			Self::Challenge => f.write_str("unusable RTSP credentials or authentication challenge"),
			Self::Limit => f.write_str("RTSP resource limit exceeded"),
			Self::State => f.write_str("invalid RTSP session state"),
			Self::Rtp => f.write_str("invalid RTP packet or source"),
			Self::Rtcp => f.write_str("invalid RTCP packet"),
			Self::Payload => f.write_str("invalid or unsupported RTP payload"),
		}
	}
}
impl std::error::Error for Error {}

/// The negotiated encoding and out-of-band parameter sets, before any media arrives.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Codec {
	H264 {
		sps: Vec<Bytes>,
		pps: Vec<Bytes>,
	},
	H265 {
		vps: Vec<Bytes>,
		sps: Vec<Bytes>,
		pps: Vec<Bytes>,
	},
	/// AudioSpecificConfig, excluding any container or ADTS header.
	Aac(Bytes),
	Opus {
		stereo: bool,
		fec: bool,
		minptime: Option<u16>,
	},
	/// Not set up: another encoding, missing or malformed required parameters, or
	/// an unusable control URL.
	Unsupported,
}

/// A media section, including formats that the driver skips during SETUP.
/// `Debug` hides the path and query of `control`.
#[derive(Clone, PartialEq, Eq)]
pub struct Stream {
	pub media: String,
	/// The encoding name, or `unsupported` when the SDP does not name one.
	pub encoding: String,
	/// The first listed payload type with a supported [`Codec`], else the first
	/// listed. The peer may still send the others on the same channel.
	pub payload_type: u8,
	/// Zero when the SDP does not state one.
	pub clock_rate: u32,
	pub channels: Option<u16>,
	/// Resolved SETUP request target. May contain a query. Empty when an
	/// unsupported stream has none.
	pub control: String,
	/// Original format parameters for `payload_type`.
	pub fmtp: String,
	pub codec: Codec,
}

impl fmt::Debug for Stream {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Stream")
			.field("media", &self.media)
			.field("encoding", &self.encoding)
			.field("payload_type", &self.payload_type)
			.field("clock_rate", &self.clock_rate)
			.field("channels", &self.channels)
			.field("control", &Redact(&self.control))
			.field("fmtp", &self.fmtp)
			.field("codec", &self.codec)
			.finish()
	}
}

/// The aggregate target and streams in SDP order. `Debug` hides URL paths and queries.
#[derive(Clone, PartialEq, Eq)]
pub struct Description {
	pub control: String,
	pub streams: Vec<Stream>,
}

impl fmt::Debug for Description {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Description")
			.field("control", &Redact(&self.control))
			.field("streams", &self.streams)
			.finish()
	}
}

impl Description {
	/// Parse a complete SDP body relative to Content-Base, Content-Location, or
	/// the DESCRIBE URL. A stream that cannot be set up becomes
	/// [`Codec::Unsupported`]. Only a malformed session is an error.
	pub fn parse(base: &str, body: &[u8]) -> Result<Self, Error> {
		let text = std::str::from_utf8(body).map_err(|_| Error::Sdp)?;
		Ok(from_api(api::describe(base, text)?))
	}
}

// Parameter set hints are optional and also arrive in band, so one that does not
// decode is dropped. The original text stays in `Stream::fmtp`.
fn nal(text: &str) -> Option<Bytes> {
	let engine = if text.ends_with('=') {
		&STANDARD
	} else {
		&STANDARD_NO_PAD
	};
	let mut unit = engine.decode(text).ok()?;
	for marker in [&[0, 0, 0, 1][..], &[0, 0, 1][..]] {
		while unit.starts_with(marker) {
			unit.drain(..marker.len());
		}
		while unit.ends_with(marker) {
			unit.truncate(unit.len() - marker.len());
		}
	}
	Some(Bytes::from(unit))
}

fn hevc(list: Vec<String>, kind: u8) -> Vec<Bytes> {
	list.iter()
		.filter_map(|item| nal(item))
		.filter(|unit| unit.len() > 2 && unit[0] >> 1 == kind && unit[1] & 7 != 0)
		.collect()
}

fn from_api(desc: api::Description) -> Description {
	let mut streams = Vec::new();
	for m in desc.media {
		let codec = match m.codec {
			api::Codec::H264(list) => {
				let (mut sps, mut pps) = (Vec::new(), Vec::new());
				for unit in list.iter().filter_map(|item| nal(item)).filter(|unit| unit.len() > 1) {
					// The top bit is forbidden_zero_bit, so a set one matches neither.
					match unit[0] & 0x9f {
						7 => sps.push(unit),
						8 => pps.push(unit),
						_ => {}
					}
				}
				Codec::H264 { sps, pps }
			}
			api::Codec::H265 { vps, sps, pps } => Codec::H265 {
				vps: hevc(vps, 32),
				sps: hevc(sps, 33),
				pps: hevc(pps, 34),
			},
			api::Codec::Aac(config) => Codec::Aac(config.into()),
			api::Codec::Opus { stereo, fec, minptime } => Codec::Opus { stereo, fec, minptime },
			api::Codec::Unsupported => Codec::Unsupported,
		};
		streams.push(Stream {
			media: m.media,
			encoding: m.encoding,
			payload_type: m.payload_type,
			clock_rate: m.clock_rate,
			channels: m.channels,
			control: m.control,
			fmtp: m.fmtp,
			codec,
		});
	}
	Description {
		control: desc.control,
		streams,
	}
}

/// One RTP-Info entry from the PLAY reply. `Debug` hides the URL path and query.
#[derive(Clone, PartialEq, Eq)]
pub struct Origin {
	pub url: String,
	/// Sequence number of the first packet.
	pub sequence: Option<u16>,
	/// RTP timestamp at the start of the range.
	pub timestamp: Option<u32>,
}

impl fmt::Debug for Origin {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("Origin")
			.field("url", &Redact(&self.url))
			.field("sequence", &self.sequence)
			.field("timestamp", &self.timestamp)
			.finish()
	}
}

/// One event. Stream numbers index the original description, including skipped entries.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
	Described(Description),
	Setup {
		stream: usize,
		rtp: u8,
		rtcp: u8,
	},
	/// Empty when PLAY omitted RTP-Info.
	Playing(Vec<Origin>),
	/// Frames on channels that were never set up, and empty ones, are dropped.
	Frame {
		stream: usize,
		channel: u8,
		payload: Bytes,
	},
	Closed,
}

/// One RTSP connection. Drop the session on any protocol error.
pub struct Session {
	core: Driver,
	credentials: Option<Credentials>,
	failed: bool,
}

fn millis(now: Duration) -> Result<u64, Error> {
	now.as_millis().try_into().map_err(|_| Error::Limit)
}

impl Session {
	/// Start with a userinfo-free RTSP URL. The driver never dials or follows redirects.
	pub fn new(url: &str, credentials: Option<Credentials>) -> Result<Self, Error> {
		Ok(Self {
			core: Driver::new(url, credentials.is_some())?,
			credentials,
			failed: false,
		})
	}

	/// Take the next request, including a due keepalive. Write it to the original
	/// connection before reading its reply. The bytes can contain credentials.
	///
	/// The keepalive is `OPTIONS`. An error reply to it (such as 403, 454, or 500)
	/// is ignored, because cameras refuse the method while still counting it as
	/// activity. A redirect is still an error. A session the server did drop shows up as frames stopping or EOF,
	/// so callers need their own media timeout. A 401 is still answered or fatal.
	pub fn transmit(&mut self, now: Duration) -> Result<Option<Bytes>, Error> {
		if self.failed {
			return Err(Error::State);
		}
		let Some(Request {
			method,
			url,
			cseq,
			session,
			channels,
			challenge,
			count,
		}) = self.core.request(millis(now)?)?
		else {
			return Ok(None);
		};
		let mut out = format!("{method} {url} RTSP/1.0\r\nCSeq: {cseq}\r\n");
		if method == "DESCRIBE" {
			out.push_str("Accept: application/sdp\r\n");
		}
		if !session.is_empty() {
			write!(out, "Session: {session}\r\n").unwrap();
		}
		if let Some((a, b)) = channels {
			write!(out, "Transport: RTP/AVP/TCP;unicast;interleaved={a}-{b}\r\n").unwrap();
		}
		if let Some(c) = challenge {
			let credentials = self.credentials.as_ref().ok_or(Error::Challenge)?;
			let value = credentials.authorization(&c, &method, &url, count);
			write!(out, "Authorization: {value}\r\n").unwrap();
		}
		out.push_str("\r\n");
		Ok(Some(out.into()))
	}

	/// Consume through one message or the end of this slice. Process any
	/// remaining bytes even when an authentication or keepalive reply returned None.
	pub fn receive(&mut self, now: Duration, input: &mut &[u8]) -> Result<Option<Event>, Error> {
		if self.failed {
			return Err(Error::State);
		}
		self.failed = true;
		let (used, signal) = self.core.receive(millis(now)?, input)?;
		let event = match signal {
			Signal::More => None,
			Signal::Described(desc) => Some(Event::Described(from_api(desc))),
			Signal::Setup { stream, rtp, rtcp } => Some(Event::Setup { stream, rtp, rtcp }),
			Signal::Playing(info) => Some(Event::Playing(
				info.into_iter()
					.map(|o| Origin {
						url: o.url,
						sequence: o.sequence,
						timestamp: o.timestamp,
					})
					.collect(),
			)),
			Signal::Frame {
				stream,
				channel,
				payload,
			} => Some(Event::Frame {
				stream,
				channel,
				payload: payload.into(),
			}),
			Signal::Closed => Some(Event::Closed),
		};
		*input = &input[used..];
		self.failed = false;
		Ok(event)
	}

	/// Wake at this time to call transmit, measured from the caller's monotonic origin.
	pub fn deadline(&self) -> Option<Duration> {
		if self.failed {
			return None;
		}
		self.core.deadline().map(Duration::from_millis)
	}

	/// Request TEARDOWN after the current exchange. Requires a negotiated Session ID.
	pub fn teardown(&mut self) -> Result<(), Error> {
		if self.failed {
			return Err(Error::State);
		}
		self.core.teardown()
	}

	/// At EOF, reject an incomplete message or unanswered request.
	pub fn finish(self) -> Result<(), Error> {
		if self.failed {
			return Err(Error::State);
		}
		if self.core.incomplete() {
			return Err(Error::Header);
		}
		Ok(())
	}
}
