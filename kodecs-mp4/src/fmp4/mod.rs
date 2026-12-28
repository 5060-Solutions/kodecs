//! Streaming fragmented MP4. All times are integral media ticks.
//! Feed arbitrary byte slices to [Demux::push], then call [Demux::finish]
//! to distinguish a complete stream from a truncated header or sample.
#![forbid(unsafe_code)]
#![cfg_attr(
	not(test),
	deny(
		clippy::unwrap_used,
		clippy::expect_used,
		clippy::panic,
		clippy::indexing_slicing,
		clippy::arithmetic_side_effects
	)
)]

use crate::{Error, FourCC, Result, api};
mod demux;
pub use demux::{Demux, Event, Sample};
mod init;
pub mod text;
pub use init::{InitTrack, TrackKind};

/// Signals from the proven forward-only engine. `Data` reports a contiguous
/// media span in the input passed to [`Stream::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Signal {
	/// Continue with the next input bytes.
	More,
	/// A complete movie header is available.
	Init,
	/// A complete movie fragment header is available.
	Fragment,
	/// Bytes from exactly one sample.
	Data {
		/// Metadata on the first span of the sample.
		sample: Option<Sample>,
		/// Number of sample bytes consumed.
		bytes: usize,
		/// Whether this span completes the sample.
		end: bool,
	},
}

/// Proven forward-only engine for transport code that wants explicit byte
/// counts instead of callback events.
pub struct Stream {
	inner: api::Stream,
}

impl Stream {
	/// Start reading with explicit limits.
	pub fn new(limits: Limits) -> Self {
		Self {
			inner: api::Stream::new(limits.into(), false),
		}
	}

	/// Borrow the most recent movie or fragment body before stepping again.
	pub fn metadata(&self) -> &[u8] {
		self.inner.metadata()
	}

	/// Supply one track's `trex` defaults when reading standalone fragments.
	/// Once defaults are supplied, only tracks with supplied defaults are emitted.
	pub fn set_defaults(&mut self, defaults: crate::Defaults) -> Result<()> {
		self.inner
			.set_defaults(api::Defaults {
				id: defaults.id,
				description: defaults.description,
				duration: defaults.duration,
				size: defaults.size,
				flags: defaults.flags,
				base: None,
				moof_relative: false,
				empty: false,
			})
			.map_err(Error::fault)
	}

	/// Consume a prefix and return its length and any resulting signal.
	pub fn step(&mut self, input: &[u8]) -> Result<(usize, Signal)> {
		let (used, signal) = self.inner.step(input).map_err(Error::fault)?;
		let signal = match signal {
			api::Signal::More => Signal::More,
			api::Signal::Init => Signal::Init,
			api::Signal::Fragment => Signal::Fragment,
			api::Signal::Data(stamp, end) => Signal::Data {
				sample: stamp.map(Into::into),
				bytes: used,
				end,
			},
		};
		Ok((used, signal))
	}

	/// Reject any partial box or sample at end of input.
	pub fn finish(&self) -> Result<()> {
		self.inner.finish().map_err(Error::fault)
	}
}

/// Per-box and per-fragment budgets used in both directions.
/// These bound encoded bytes, excluding box headers. Media bytes stream directly.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
	/// Largest metadata box body in bytes.
	pub metadata: usize,
	/// Largest number of samples across all runs of a fragment.
	pub samples: u64,
	/// Largest mdat body in bytes.
	pub media: u64,
}

impl From<Limits> for api::Limits {
	fn from(l: Limits) -> Self {
		Self {
			metadata: l.metadata as u64,
			samples: l.samples,
			media: l.media,
		}
	}
}

/// A sample in decode order. Entries in a run specify the same fields,
/// except for mixed durations with [Mux::mp4_atom]. An omitted column uses
/// the corresponding track default.
#[derive(Clone, Copy, Debug)]
pub struct Input<'a> {
	/// Bytes to forward unchanged.
	pub data: &'a [u8],
	/// Explicit length, which must equal the slice length if present.
	pub size: Option<u32>,
	/// Duration in media ticks. `None` preserves an unknown duration.
	pub duration: Option<u32>,
	/// ISO sample flags.
	pub flags: Option<u32>,
	/// PTS minus DTS in media ticks.
	pub composition: Option<i64>,
}

impl<'a> Input<'a> {
	/// Use explicit sizes, durations, flags and offsets throughout the run.
	pub fn new(data: &'a [u8], duration: u32, flags: u32, composition: i64) -> Result<Self> {
		Ok(Self {
			data,
			size: Some(size(data)?),
			duration: Some(duration),
			flags: Some(flags),
			composition: Some(composition),
		})
	}
}

fn size(data: &[u8]) -> Result<u32> {
	u32::try_from(data.len()).map_err(|_| Error::TooLarge(FourCC::new(*b"mdat")))
}

/// Configuration for a single-track fragment (one traf and trun).
#[derive(Clone, Copy, Debug)]
pub struct Run {
	/// Track ID and overrides. Absent fields are omitted so an initialization
	/// segment's `trex` defaults remain active.
	pub defaults: crate::Defaults,
	/// Sequence number to write to mfhd.
	pub sequence: u32,
	/// Base decode time to write to tfdt.
	pub decode_time: u64,
	/// First sample override, mutually exclusive with per-sample flags.
	pub first_flags: Option<u32>,
}

impl Run {
	/// Create a run with explicit sample fields.
	pub fn new(id: u32, sequence: u32, decode_time: u64) -> Self {
		Self {
			defaults: crate::Defaults {
				id,
				description: None,
				duration: None,
				size: None,
				flags: None,
			},
			sequence,
			decode_time,
			first_flags: None,
		}
	}
}

/// Writes initialization segments and fragments. No sample data is retained.
pub struct Mux {
	limits: Limits,
	legacy: bool,
}

impl Mux {
	/// Use the same limits as the consumer.
	pub fn new(limits: Limits) -> Self {
		Self { limits, legacy: false }
	}

	/// Encode fragments with the layout used by mp4-atom 0.18.0.
	///
	/// This keeps an implicit base for the single track, prefers version 1
	/// signed composition offsets and uses first-sample flags for a lone
	/// sample. In a run with mixed duration presence, omitted durations are
	/// written as zero (unknown), overriding track defaults. An all-absent
	/// column still inherits the track default. Other fields must be uniform.
	/// Use [Self::new] for CMAF's explicit default-base-is-moof flag.
	pub fn mp4_atom(limits: Limits) -> Self {
		Self { limits, legacy: true }
	}

	/// Synthesize an initialization segment. `brands` is the raw `ftyp` body
	/// containing the four-byte major brand, four-byte minor version, and zero
	/// or more four-byte compatible brands. `entry_body` is the complete
	/// sample-entry body after `entry_kind`, including the codec configuration.
	pub fn init(brands: &[u8], tracks: &[InitTrack<'_>], mut emit: impl FnMut(&[u8])) -> Result<()> {
		if brands.len() < 8 || !brands.len().is_multiple_of(4) {
			return Err(Error::Invalid(FourCC::new(*b"ftyp")));
		}
		let mut native = Vec::new();
		native.try_reserve(tracks.len()).map_err(|_| Error::OutputOverflow)?;
		for track in tracks {
			native.push(api::InitTrack {
				id: track.id,
				timescale: track.timescale,
				kind: match track.kind {
					TrackKind::Video => 0,
					TrackKind::Audio => 1,
					TrackKind::Text => 2,
				},
				width: track.width,
				height: track.height,
				entry_kind: track.entry_kind.into(),
				entry_body: track.entry_body,
				defaults: api::Values {
					duration: track.duration,
					size: track.size,
					flags: track.flags,
					description: 1,
				},
				media_start: track.media_start,
			});
		}
		let bytes = api::init(brands, native).map_err(Error::fault)?;
		emit(bytes.as_slice());
		Ok(())
	}

	/// Validate the entire run before calling the sink. The first slice
	/// contains moof and the mdat header. Each subsequent slice is exactly
	/// one input sample. Returns the next DTS, excluding any unknown duration.
	/// An empty slice writes a duration-is-empty fragment.
	pub fn fragment(&self, run: Run, samples: &[Input<'_>], mut emit: impl FnMut(&[u8])) -> Result<u64> {
		if samples.len() as u64 > self.limits.samples {
			return Err(Error::TooManyFragmentSamples(samples.len() as u64));
		}
		let d = run.defaults;
		let info = api::Run {
			id: d.id,
			sequence: run.sequence,
			base: run.decode_time,
			first_flags: run.first_flags,
			legacy: self.legacy,
			defaults: api::Defaults {
				id: d.id,
				description: d.description,
				duration: d.duration,
				size: d.size,
				flags: d.flags,
				base: None,
				moof_relative: false,
				empty: false,
			},
		};
		let mut rows = Vec::new();
		rows.try_reserve_exact(samples.len())
			.map_err(|_| Error::OutputOverflow)?;
		for entry in samples {
			rows.push(api::Row {
				fields: api::Sample {
					size: entry.size,
					duration: entry.duration,
					flags: entry.flags,
					composition: entry.composition,
				},
				bytes: size(entry.data)?,
			});
		}
		let written = api::fragment(info, rows, self.limits.into()).map_err(Error::fault)?;
		emit(&written.header);
		for entry in samples {
			emit(entry.data);
		}
		Ok(written.next_dts)
	}
}
