//! Opaque codec sample entries for initializing a CMAF track.

use crate::FourCC;

/// The media kind used when synthesizing a track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrackKind {
	Video,
	Audio,
	Text,
}

/// One track in a synthesized initialization segment.
#[derive(Clone, Copy, Debug)]
pub struct InitTrack<'a> {
	pub id: u32,
	pub timescale: u32,
	pub kind: TrackKind,
	pub width: u16,
	pub height: u16,
	pub entry_kind: FourCC,
	pub entry_body: &'a [u8],
	pub duration: u32,
	pub size: u32,
	pub flags: u32,
	/// Media time presented at the start of the track, such as an Opus pre-skip.
	pub media_start: Option<u64>,
}
