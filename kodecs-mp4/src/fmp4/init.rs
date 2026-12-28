//! Opaque codec sample entries for initializing a CMAF track.

use crate::FourCC;

/// The media kind used when synthesizing a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
	/// Visual media.
	Video,
	/// Sound media.
	Audio,
	/// Timed text or subtitles.
	Text,
}

/// One track in a synthesized initialization segment.
#[derive(Clone, Copy, Debug)]
pub struct InitTrack<'a> {
	/// Unique nonzero track ID.
	pub id: u32,
	/// Media ticks per second, nonzero.
	pub timescale: u32,
	/// Media handler to write.
	pub kind: TrackKind,
	/// Displayed width in pixels, zero for sound.
	pub width: u16,
	/// Displayed height in pixels, zero for sound.
	pub height: u16,
	/// Four-character sample format.
	pub entry_kind: FourCC,
	/// Complete sample entry after its size and type, including codec boxes.
	pub entry_body: &'a [u8],
	/// Default sample duration in ticks.
	pub duration: u32,
	/// Default sample size in bytes.
	pub size: u32,
	/// Default ISO sample flags.
	pub flags: u32,
	/// Media time presented at the start of the track, such as an Opus pre-skip.
	pub media_start: Option<u64>,
}
