use crate::api::{
	self, Layout, Media, Record, check_argument, header, media_header, read_track, script_header, tag, write_header,
	write_script_header, write_tag, write_track,
};

/// Why FLV bytes or fields were refused.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Error {
	/// The input ends before the field, record or file header does.
	Short,
	/// The file signature, version, flags or data offset is invalid.
	Header,
	/// The tag type is unknown or its stream ID is not zero.
	Tag,
	/// A PreviousTagSize differs from the record before it.
	PreviousSize,
	/// A size does not fit its 24-bit field.
	TooLarge,
	/// The media packet is invalid or unsupported.
	Packet,
	/// The composition time is out of range or not allowed in this packet.
	CompositionTime,
	/// The AMF0 script data is invalid or nested too deeply.
	Script,
	/// The legacy codec is not AAC, MP3 or AVC.
	UnsupportedCodec,
}

impl Error {
	fn from_core(error: api::Error) -> Self {
		match error {
			api::Error::Short => Self::Short,
			api::Error::Header => Self::Header,
			api::Error::Tag => Self::Tag,
			api::Error::PreviousSize => Self::PreviousSize,
			api::Error::TooLarge => Self::TooLarge,
			api::Error::Packet => Self::Packet,
			api::Error::CompositionTime => Self::CompositionTime,
			api::Error::Script => Self::Script,
			api::Error::UnsupportedCodec => Self::UnsupportedCodec,
		}
	}
}

impl std::fmt::Display for Error {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(match self {
			Self::Short => "incomplete FLV input",
			Self::Header => "invalid FLV file header",
			Self::Tag => "invalid FLV tag type or stream ID",
			Self::PreviousSize => "incorrect FLV PreviousTagSize",
			Self::TooLarge => "FLV field too large",
			Self::Packet => "invalid or unsupported FLV media packet",
			Self::CompositionTime => "invalid FLV composition time",
			Self::Script => "invalid FLV script data",
			Self::UnsupportedCodec => "unsupported legacy FLV codec",
		})
	}
}
impl std::error::Error for Error {}

/// FLV v1 file header, preserving any extension after the fixed nine bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header<'a> {
	/// Whether audio tags are present in the file.
	pub audio: bool,
	/// Whether video tags are present in the file.
	pub video: bool,
	/// Bytes between the fixed header and `PreviousTagSize0`.
	pub extension: &'a [u8],
}

impl<'a> Header<'a> {
	/// Consume one file header including PreviousTagSize0. Errors leave the cursor unchanged.
	pub fn read(input: &mut &'a [u8]) -> Result<Self, Error> {
		let (audio, video, n) = header(input).map_err(Error::from_core)?;
		let (bytes, rest) = input.split_at(n);
		*input = rest;
		Ok(Self {
			audio,
			video,
			extension: &bytes[9..n - 4],
		})
	}

	/// Append a file header including PreviousTagSize0.
	pub fn write(self, out: &mut Vec<u8>) -> Result<(), Error> {
		out.extend_from_slice(&write_header(self.audio, self.video, self.extension.len()).map_err(Error::from_core)?);
		out.extend_from_slice(self.extension);
		out.extend_from_slice(&[0; 4]);
		Ok(())
	}
}

/// An FLV tag, borrowing the bare body. Framing is independent of codec support.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tag<'a> {
	/// Audio (8), video (9) or script data (18).
	pub kind: u8,
	/// Milliseconds including the extended timestamp byte.
	pub timestamp: u32,
	/// The complete bare audio, video, or script body.
	pub body: &'a [u8],
}

impl<'a> Tag<'a> {
	/// Consume one complete tag including its trailer. On any error the cursor is unchanged.
	pub fn read(input: &mut &'a [u8]) -> Result<Self, Error> {
		let (kind, timestamp, n) = tag(input).map_err(Error::from_core)?;
		let (bytes, rest) = input.split_at(n);
		*input = rest;
		Ok(Self {
			kind,
			timestamp,
			body: &bytes[11..n - 4],
		})
	}

	/// Append a framed tag. The reserved stream ID is always zero.
	pub fn write(self, out: &mut Vec<u8>) -> Result<(), Error> {
		let (prefix, trailer) = write_tag(self.kind, self.timestamp, self.body.len()).map_err(Error::from_core)?;
		out.extend_from_slice(&prefix);
		out.extend_from_slice(self.body);
		out.extend_from_slice(&trailer);
		Ok(())
	}
}

/// What every track of a media message carries.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Packet {
	/// Codec configuration, such as avcC or av1C.
	SequenceStart,
	/// Coded samples, with a composition time for AVC, HEVC and VVC.
	CodedFrames,
	/// The end of the sequence.
	SequenceEnd,
	/// Coded video samples whose composition time is implicitly zero.
	CodedFramesX,
	/// AMF0 metadata about the video track, such as `colorInfo`.
	Metadata,
	/// The audio channel layout.
	MultichannelConfig,
	/// Video configuration in MPEG-2 TS form.
	Mpeg2TsSequenceStart,
}

/// The common part of a tag. Even legacy codecs are named by their FourCC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MediaHeader {
	/// Audio, or video with its frame type.
	pub media: Media,
	/// How the message lays out its tracks.
	pub layout: Layout,
	/// What each track carries.
	pub packet: Packet,
	/// The codec of every track, or of the first for [`Layout::ManyCodecs`].
	pub codec: [u8; 4],
}

impl MediaHeader {
	fn from_core(header: api::MediaHeader) -> Self {
		Self {
			media: header.media,
			layout: header.layout,
			packet: match header.packet {
				api::Packet::SequenceStart => Packet::SequenceStart,
				api::Packet::CodedFrames => Packet::CodedFrames,
				api::Packet::SequenceEnd => Packet::SequenceEnd,
				api::Packet::CodedFramesX => Packet::CodedFramesX,
				api::Packet::Metadata => Packet::Metadata,
				api::Packet::MultichannelConfig => Packet::MultichannelConfig,
				api::Packet::Mpeg2TsSequenceStart => Packet::Mpeg2TsSequenceStart,
			},
			codec: header.codec,
		}
	}

	fn into_core(self) -> api::MediaHeader {
		api::MediaHeader {
			media: self.media,
			layout: self.layout,
			packet: match self.packet {
				Packet::SequenceStart => api::Packet::SequenceStart,
				Packet::CodedFrames => api::Packet::CodedFrames,
				Packet::SequenceEnd => api::Packet::SequenceEnd,
				Packet::CodedFramesX => api::Packet::CodedFramesX,
				Packet::Metadata => api::Packet::Metadata,
				Packet::MultichannelConfig => api::Packet::MultichannelConfig,
				Packet::Mpeg2TsSequenceStart => api::Packet::Mpeg2TsSequenceStart,
			},
			codec: self.codec,
		}
	}
}

/// One decoded track. The shared packet type and frame type are in the media header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Track<'a> {
	/// Explicit multitrack ID, or zero for a legacy or single-track body.
	pub id: u8,
	/// FourCC codec name. Legacy AAC, MP3, and AVC use their enhanced names.
	pub codec: [u8; 4],
	/// Signed milliseconds, zero for formats without a composition time.
	pub composition_time: i32,
	/// Raw configuration or sample bytes, excluding any composition time.
	pub payload: &'a [u8],
}

/// Validated tracks of one bare audio or video message, in wire order.
#[derive(Clone, Debug)]
pub struct Tracks<'a> {
	header: api::MediaHeader,
	remaining: Option<&'a [u8]>,
}

fn split(h: api::MediaHeader, bytes: &[u8]) -> Result<(Track<'_>, Option<&[u8]>), Error> {
	let Record {
		id,
		codec,
		composition_time,
		start,
		end,
	} = read_track(h, bytes).map_err(Error::from_core)?;
	let (record, tail) = bytes.split_at(end);
	Ok((
		Track {
			id,
			codec,
			composition_time,
			payload: &record[start..],
		},
		(!tail.is_empty()).then_some(tail),
	))
}

impl<'a> Tracks<'a> {
	/// Parse a complete tag body without a file header. Check all records
	/// before exposing the first, without allocating according to a peer count.
	pub fn parse(video: bool, body: &'a [u8]) -> Result<Self, Error> {
		let (header, start) = media_header(video, body).map_err(Error::from_core)?;
		let remaining = Some(&body[start..]);
		let mut cursor = remaining;
		while let Some(bytes) = cursor {
			cursor = split(header, bytes)?.1;
		}
		Ok(Self { header, remaining })
	}

	/// Return the shared media and packet header.
	pub fn header(&self) -> MediaHeader {
		MediaHeader::from_core(self.header)
	}
}

impl<'a> Iterator for Tracks<'a> {
	type Item = Track<'a>;
	fn next(&mut self) -> Option<Self::Item> {
		let (track, tail) = split(self.header, self.remaining?).expect("validated immutable tag");
		self.remaining = tail;
		Some(track)
	}
}

impl MediaHeader {
	/// Encode one bare message. The codec is shared except for ManyCodecs,
	/// where it names the first track. Only the two many-track layouts accept
	/// multiple records.
	pub fn encode<'a>(self, tracks: impl IntoIterator<Item = Track<'a>>) -> Result<Vec<u8>, Error> {
		let header = self.into_core();
		let mut out = Vec::new();
		for track in tracks {
			let prefix = write_track(
				header,
				out.is_empty(),
				track.id,
				track.codec,
				track.composition_time,
				track.payload.len(),
			)
			.map_err(Error::from_core)?;
			if prefix.len() + track.payload.len() > 0xff_ffff - out.len() {
				return Err(Error::TooLarge);
			}
			out.extend_from_slice(&prefix);
			out.extend_from_slice(track.payload);
		}
		if out.is_empty() {
			return Err(Error::Packet);
		}
		Ok(out)
	}
}

/// A script event and its encoded AMF0 argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Script<'a> {
	/// AMF0 event name, including `@setDataFrame` when that wrapper is present.
	pub name: &'a [u8],
	/// One AMF0 value, or the nested event name and value for `@setDataFrame`.
	pub argument: &'a [u8],
}

fn validate_script_argument(name: &[u8], argument: &[u8]) -> Result<(), Error> {
	if name == b"@setDataFrame" {
		let n = script_header(argument).map_err(Error::from_core)?;
		if &argument[3..n] != b"onMetaData" {
			return Err(Error::Script);
		}
		check_argument(&argument[n..]).map_err(Error::from_core)?;
	} else {
		check_argument(argument).map_err(Error::from_core)?;
	}
	Ok(())
}

impl<'a> Script<'a> {
	/// Parse and validate one ScriptData body without copying it.
	pub fn parse(body: &'a [u8]) -> Result<Self, Error> {
		let n = script_header(body).map_err(Error::from_core)?;
		validate_script_argument(&body[3..n], &body[n..])?;
		Ok(Self {
			name: &body[3..n],
			argument: &body[n..],
		})
	}

	/// Encode a validated ScriptData body.
	pub fn encode(self) -> Result<Vec<u8>, Error> {
		let prefix = write_script_header(self.name.len(), self.argument.len()).map_err(Error::from_core)?;
		validate_script_argument(self.name, self.argument)?;
		Ok([prefix.as_slice(), self.name, self.argument].concat())
	}
}
