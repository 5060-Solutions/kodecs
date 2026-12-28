//! POC is a timestamp only when the stream declares a proportional clock.
//!
//! kodecs-h264 owns AVC syntax and kodecs-h265 HEVC syntax. Only owned POC state
//! survives between calls.

use std::sync::Arc;

use bytes::Bytes;
/// Keep explicit PTS in the source scale and inferred POC times in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Timestamp {
	/// An explicit 90 kHz presentation time.
	Ticks(u64),
	/// A timestamp reconstructed from the proportional POC clock.
	Micros(u64),
}
impl Timestamp {
	fn parts(self) -> (u64, u64) {
		match self {
			Self::Ticks(n) => (n, 90_000),
			Self::Micros(n) => (n, 1_000_000),
		}
	}
	/// Presentation time in whole microseconds, rounded down.
	#[cfg(test)]
	pub(crate) fn micros(self) -> u128 {
		let (value, scale) = self.parts();
		u128::from(value) * 1_000_000 / u128::from(scale)
	}
}

use super::Unit;
use crate::error::{Error, Result, VideoTimingKind, malformed};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Rate {
	numerator: u64,
	denominator: u32,
}

impl Rate {
	/// A clock of `numerator / denominator` seconds per POC step; `None` unless both are
	/// positive, as the VUI requires (E.2.1), so a malformed one signals no clock.
	fn new(numerator: u64, denominator: u32) -> Option<Self> {
		(numerator > 0 && denominator > 0).then_some(Self { numerator, denominator })
	}
}

#[derive(Clone, Copy)]
struct Anchor {
	poc: i64,
	pts: Timestamp,
	rate: Rate,
}

#[derive(Default)]
/// Picture order and parameter-set state for one elementary stream.
pub struct Clock {
	/// Whether the stream signals proportional POC timing.
	pub temporal_poc: bool,
	avc: kodecs_h264::PocTracker,
	hevc: Option<kodecs_h265::PocTracker>,
	anchor: Option<Anchor>,
	/// Updated in place as each access unit parses, since kodecs-h264's parser has no `Clone` to
	/// stage an update with, and dropped when a parameter set fails.
	avc_ctx: Option<kodecs_h264::Parser>,
	hevc_ctx: Option<Arc<kodecs_h265::Parser>>,
	hevc_update: Option<Option<Arc<kodecs_h265::Parser>>>,
	/// The retained parameter-set revision last offered by [`bootstrap`](Self::bootstrap).
	bootstrapped: Option<u64>,
}

#[expect(
	clippy::arithmetic_side_effects,
	reason = "POC differences are widened to i128 and rates are nonzero, with checked scaling"
)]
impl Clock {
	/// Reset picture order and anchors while retaining known parameter sets.
	pub fn reset(&mut self) {
		self.avc.reset();
		self.hevc = None;
		self.anchor = None;
		self.hevc_update = None;
	}

	/// Whether to parse the splitter's retained parameter sets, at `revision`, ahead of the next
	/// access unit. Only a clock without a parser context needs them, and each revision is offered
	/// once: sets the parser refuses would otherwise be re-parsed for every picture until new ones
	/// arrive. Sets carried inline in an access unit are always parsed.
	pub fn bootstrap(&mut self, revision: u64) -> bool {
		let primed = self.avc_ctx.is_some() || self.hevc_ctx.is_some();
		!primed && self.bootstrapped.replace(revision) != Some(revision)
	}

	/// Commit staged HEVC parameter sets after the caller accepts this access unit.
	pub fn commit(&mut self) {
		if let Some(ctx) = self.hevc_update.take() {
			self.hevc_ctx = ctx;
		}
	}

	fn stamp(&mut self, explicit: Option<Timestamp>, poc: i64, rate: Option<Rate>, reset: bool) -> Result<Timestamp> {
		if reset {
			self.anchor = None;
		}
		let Some(rate) = rate else {
			self.anchor = None;
			return explicit.ok_or(Error::MissingTimestampAnchor);
		};
		if let Some(pts) = explicit {
			self.anchor = Some(Anchor { poc, pts, rate });
			return Ok(pts);
		}
		let anchor = self
			.anchor
			.filter(|anchor| anchor.rate == rate)
			.ok_or(Error::MissingTimestampAnchor)?;
		// Always measure from the explicit anchor, retaining fractional ticks rather
		// than accumulating the rounding error of a frame-by-frame increment.
		let (value, scale) = anchor.pts.parts();
		let scale = i128::from(scale);
		let denominator = scale
			.checked_mul(rate.denominator.into())
			.ok_or_else(|| malformed!("TS video timestamp overflow"))?;
		let delta = (i128::from(poc) - i128::from(anchor.poc))
			.checked_mul(i128::from(rate.numerator))
			.and_then(|n| n.checked_mul(scale));
		let micros = i128::from(value)
			.checked_mul(rate.denominator.into())
			.and_then(|n| n.checked_add(delta?))
			.and_then(|n| n.checked_mul(1_000_000))
			// Division truncates toward zero, so a negative time under a microsecond would read as 0.
			.filter(|n| *n >= 0)
			.and_then(|n| u64::try_from(n / denominator).ok())
			.ok_or_else(|| malformed!("TS video timestamp outside the media clock"))?;
		Ok(Timestamp::Micros(micros))
	}

	/// Time one AVC access unit, supplying retained parameter sets when bootstrap requests them.
	pub fn avc<'a>(&mut self, unit: &Unit, params: impl Iterator<Item = &'a Bytes>) -> Result<Timestamp> {
		let bootstrap: Vec<_> = match self.avc_ctx {
			None => params.cloned().collect(),
			Some(_) => Vec::new(),
		};
		// The assembly already bounds an access unit, so the parser needs no budget of its own.
		let mut ctx = self
			.avc_ctx
			.take()
			.unwrap_or_else(|| kodecs_h264::Parser::new(usize::MAX));
		let parsed = (|| {
			for bytes in bootstrap.into_iter().chain(nals(&unit.data).map_err(Failure::Picture)?) {
				// Only parameter sets and slice headers (whole slices or data partition A) bear on
				// timing; a damaged SEI or extension unit must not cost the access unit its clock.
				let kind = bytes.first().map(|byte| byte & 0x1f);
				if !matches!(kind, Some(1 | 2 | 5 | 7 | 8)) {
					continue;
				}
				let failure = if matches!(kind, Some(7 | 8)) {
					Failure::Sets
				} else {
					Failure::Picture
				};
				let header = kodecs_h264::Nalu::new(&bytes, usize::MAX)
					.map_err(|err| failure(err.to_string()))?
					.header;
				// Parameter sets are stored, and an updated SPS brings the PPSs naming it up to date.
				let kodecs_h264::Unit::Slice { header: hdr, sps, .. } = ctx.parse(&bytes).map_err(|err| match err {
					kodecs_h264::Error::Missing if !matches!(kind, Some(7 | 8)) => {
						Failure::MissingSets(err.to_string())
					}
					_ => failure(err.to_string()),
				})?
				else {
					continue;
				};
				let rate = sps
					.vui
					.as_ref()
					.and_then(|vui| vui.timing)
					.filter(|timing| self.temporal_poc && timing.fixed_frame_rate)
					.and_then(|timing| Rate::new(timing.num_units_in_tick.into(), timing.time_scale));
				let (output, update) = self
					.avc
					.derive(header, &hdr, &sps)
					.map_err(|err| Failure::Picture(err.to_string()))?;
				return Ok((
					output.pic_order_cnt,
					rate,
					header.type_ == kodecs_h264::NaluType::SliceIdr,
					output.mmco5,
					update,
				));
			}
			Err(Failure::MissingPicture)
		})();
		let (poc, rate, reset, mmco5, update) = match parsed {
			Ok(parsed) => {
				self.avc_ctx = Some(ctx);
				parsed
			}
			Err(failure) => {
				self.reset();
				if !matches!(failure, Failure::Sets(_)) {
					self.avc_ctx = Some(ctx);
				}
				return unit.pts.ok_or_else(|| failure.into_error());
			}
		};
		let pts = self.stamp(unit.pts, poc, rate, reset)?;
		self.avc.commit(update);
		// MMCO 5 renumbers the current picture to zero for subsequent POC
		// derivation. Its presentation time is still the one just calculated.
		if mmco5 {
			self.anchor = rate.map(|rate| Anchor { poc: 0, pts, rate });
		}
		Ok(pts)
	}

	/// Time one HEVC access unit and stage parameter sets until [`Self::commit`].
	pub fn hevc<'a>(&mut self, unit: &Unit, params: impl Iterator<Item = &'a Bytes>) -> Result<Timestamp> {
		// The assembly already bounds an access unit, so the parser needs no budget of its own.
		let mut ctx = self
			.hevc_ctx
			.clone()
			.unwrap_or_else(|| Arc::new(kodecs_h265::Parser::new(usize::MAX)));
		let parsed = (|| {
			let bootstrap: Vec<_> = if self.hevc_ctx.is_none() {
				params.cloned().collect()
			} else {
				Vec::new()
			};
			for bytes in bootstrap.into_iter().chain(nals(&unit.data).map_err(Failure::Picture)?) {
				// Only parameter sets and slices bear on timing; a damaged SEI or metadata unit must
				// not cost the access unit its clock.
				let kind = kodecs_h265::NaluType::new(bytes.first().map_or(0, |byte| byte >> 1 & 0x3f));
				if !kind.is_vcl() && kind != kodecs_h265::NaluType::Sps && kind != kodecs_h265::NaluType::Pps {
					continue;
				}
				let failure = if kind.is_vcl() { Failure::Picture } else { Failure::Sets };
				let nal = kodecs_h265::Nalu::new(&bytes, usize::MAX).map_err(|err| failure(err.to_string()))?;
				let header = nal.header;
				match header.type_ {
					// Pictures are timed by their base layer, whose slices only reference its own sets.
					kodecs_h265::NaluType::Sps | kodecs_h265::NaluType::Pps if header.nuh_layer_id > 0 => {}
					kodecs_h265::NaluType::Sps => {
						Arc::make_mut(&mut ctx)
							.parse_sps(&nal)
							.map_err(|err| Failure::Sets(err.to_string()))?;
					}
					kodecs_h265::NaluType::Pps => {
						// A refused PPS whose id reads drops that id from the parser, so only slices
						// naming it lose their clock; one without a readable id could leave any set stale.
						if let Err(err) = Arc::make_mut(&mut ctx).parse_pps(&nal) {
							kodecs_h265::Pps::peek_id(nal.payload()).map_err(|_| Failure::Sets(err.to_string()))?;
						}
					}
					kind if kind.is_vcl() => {
						if header.nuh_layer_id > 0 {
							return Err(Failure::UnsupportedMultilayer);
						}
						let (hdr, sps, _width, rate) = hevc_picture(Arc::make_mut(&mut ctx), nal)?;
						let tracker = self.hevc.unwrap_or_default();
						let (output, update) = tracker
							.derive(header, &hdr, &sps)
							.map_err(|err| Failure::Picture(err.to_string()))?;
						return Ok((output.pic_order_cnt, rate, output.no_rasl_output_flag, tracker, update));
					}
					_ => {}
				}
			}
			Err(Failure::MissingPicture)
		})();
		match parsed {
			Ok((poc, rate, reset, mut tracker, update)) => {
				self.hevc_update = Some(Some(ctx));
				let pts = self.stamp(unit.pts, poc, rate, reset)?;
				tracker.commit(update);
				self.hevc = Some(tracker);
				Ok(pts)
			}
			Err(failure) => {
				self.reset();
				self.hevc_update = Some(match failure {
					Failure::Picture(_) => Some(ctx),
					Failure::MissingPicture | Failure::UnsupportedMultilayer => Some(ctx),
					Failure::Sets(_) => None,
					Failure::MissingSets(_) => Some(ctx),
				});
				unit.pts.ok_or_else(|| failure.into_error())
			}
		}
	}
}

/// Why an access unit's timing failed to parse, which decides whether the parser survives it.
#[derive(Debug)]
enum Failure {
	/// A parameter set was refused in a way that could leave the parser's sets stale.
	Sets(String),
	/// A picture named a parameter set that is absent, while the other retained sets remain valid.
	MissingSets(String),
	/// The picture was refused, leaving the parser's sets intact: kodecs drops only the PPS a
	/// slice names when that PPS no longer parses.
	Picture(String),
	/// No picture-bearing slice was available in the access unit.
	MissingPicture,
	/// The access unit uses a multilayer feature this timing path does not support.
	UnsupportedMultilayer,
}

impl Failure {
	fn into_error(self) -> Error {
		let (kind, detail) = match self {
			Self::Sets(detail) | Self::MissingSets(detail) => (VideoTimingKind::ParameterSet, detail),
			Self::Picture(detail) => (VideoTimingKind::SliceHeader, detail),
			Self::MissingPicture => (VideoTimingKind::MissingPicture, "no picture-bearing slice".to_owned()),
			Self::UnsupportedMultilayer => (
				VideoTimingKind::UnsupportedMultilayer,
				"multilayer HEVC timing is unsupported".to_owned(),
			),
		};
		Error::VideoTiming { kind, detail }
	}
}

/// The first slice header, its SPS, and any proportional clock of the picture whose first slice
/// segment `nal` is. A slice brings the PPS it names up to date with a changed SPS.
#[expect(
	clippy::arithmetic_side_effects,
	reason = "the VUI clock fields are widened before forming the period"
)]
fn hevc_picture(
	ctx: &mut kodecs_h265::Parser,
	nal: kodecs_h265::Nalu,
) -> std::result::Result<(kodecs_h265::SliceHeader, Arc<kodecs_h265::Sps>, u32, Option<Rate>), Failure> {
	let hdr = ctx
		.parse_slice_header(nal)
		.map_err(|err| match err {
			kodecs_h265::Error::MissingPps(_) | kodecs_h265::Error::MissingSps(_) => {
				Failure::MissingSets(err.to_string())
			}
			_ => Failure::Picture(err.to_string()),
		})?
		.header;
	// Only an access unit's first slice segment times it; a later or dependent one carries
	// no POC of its own.
	if !hdr.first_slice_segment_in_pic_flag {
		return Err(Failure::Picture("missing first independent HEVC slice".to_owned()));
	}
	let pps = ctx
		.get_pps(hdr.pic_parameter_set_id)
		.ok_or_else(|| Failure::MissingSets("missing HEVC PPS".to_owned()))?;
	let sps = Arc::clone(&pps.sps);
	let vui = &sps.vui_parameters;
	let rate = (sps.vui_parameters_present_flag && vui.timing_info_present_flag && vui.poc_proportional_to_timing_flag)
		.then(|| {
			Rate::new(
				u64::from(vui.num_units_in_tick) * (u64::from(vui.num_ticks_poc_diff_one_minus1) + 1),
				vui.time_scale,
			)
		})
		.flatten();
	let width = u32::from(sps.log2_max_pic_order_cnt_lsb_minus4) + 4;
	Ok((hdr, sps, width, rate))
}

fn nals(mut data: &[u8]) -> Result<Vec<Bytes>, String> {
	let mut nals = Vec::new();
	while let Some(nal) = kodecs_h264::split_annex_b(&mut data, usize::MAX).map_err(|err| err.to_string())? {
		nals.push(Bytes::copy_from_slice(nal));
	}
	Ok(nals)
}

#[cfg(test)]
mod test;
