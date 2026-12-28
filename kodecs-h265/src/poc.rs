//! Picture order count and access-unit framing helpers.

use crate::{Error, NaluHeader, Result, SliceHeader, Sps};

/// Classifies the start of an Annex-B H.265 NAL unit.
///
/// The first result is whether the NAL starts a base-layer picture or its
/// leading non-VCL data. The second result is whether it is a VCL slice. Only
/// the header bytes needed by clauses 7.4.2.4.4 and F.7.4.2.4.4 are inspected.
pub fn au_boundary(nal: &[u8]) -> Result<(bool, bool)> {
	let [first, second, ..] = *nal else {
		return Err(Error::Eof);
	};
	if first & 0x80 != 0 {
		return Err(Error::Invalid("forbidden_zero_bit"));
	}
	let kind = (first >> 1) & 63;
	let layer = (first & 1) << 5 | second >> 3;
	if second & 7 == 0 {
		return Err(Error::Invalid("nuh_temporal_id_plus1"));
	}
	let slice = matches!(kind, 0..=9 | 16..=21);
	let first_slice = if slice {
		let Some(&third) = nal.get(2) else {
			return Err(Error::Eof);
		};
		third & 0x80 != 0
	} else {
		matches!(kind, 32..=35 | 39 | 41..=44 | 48..=55)
	};
	Ok((first_slice && layer == 0, slice))
}

/// The derived H.265 picture order count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocOutput {
	/// `PicOrderCntMsb` from 8.3.1.
	pub pic_order_cnt_msb: i64,
	/// `slice_pic_order_cnt_lsb` widened to the output type.
	pub slice_pic_order_cnt_lsb: i64,
	/// `PicOrderCntVal` from 8.3.1.
	pub pic_order_cnt: i64,
	/// `NoRaslOutputFlag` for this picture.
	pub no_rasl_output_flag: bool,
	/// `NoOutputOfPriorPicsFlag` for this picture.
	pub no_output_of_prior_pics_flag: bool,
	/// Whether this picture becomes `PrevTid0Pic` after it is stored.
	pub valid_for_prev_tid0_pic: bool,
}

/// A state transition returned by [`PocTracker::derive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocUpdate {
	prev: Option<(i64, i64)>,
	first_picture_in_bitstream: bool,
	first_picture_after_eos: bool,
}

/// H.265 clause 8.3.1 picture order state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocTracker {
	prev: Option<(i64, i64)>,
	first_picture_in_bitstream: bool,
	first_picture_after_eos: bool,
}

impl Default for PocTracker {
	fn default() -> Self {
		Self {
			prev: None,
			first_picture_in_bitstream: true,
			first_picture_after_eos: true,
		}
	}
}

impl PocTracker {
	/// Creates a tracker with the stream-start state and an optional previous TemporalId 0 picture.
	pub fn seeded(first_picture_in_bitstream: bool, first_picture_after_eos: bool, prev: Option<(i64, i64)>) -> Self {
		Self {
			prev,
			first_picture_in_bitstream,
			first_picture_after_eos,
		}
	}

	/// Derives a picture without changing this tracker.
	pub fn derive(&self, nal: NaluHeader, header: &SliceHeader, sps: &Sps) -> Result<(PocOutput, PocUpdate)> {
		let first_picture_in_bitstream = self.first_picture_in_bitstream;
		let first_picture_after_eos = self.first_picture_after_eos;
		let no_rasl_output_flag = nal.type_.is_idr()
			|| nal.type_.is_bla()
			|| (nal.type_.is_cra() && (first_picture_in_bitstream || first_picture_after_eos || self.prev.is_none()));
		let max = 1_i64
			.checked_shl(u32::from(sps.log2_max_pic_order_cnt_lsb_minus4) + 4)
			.ok_or(Error::Fit(i64::MAX))?;
		let lsb = i64::from(header.pic_order_cnt_lsb);
		let msb = if nal.type_.is_irap() && no_rasl_output_flag {
			Some(0)
		} else if let Some((prev_msb, prev_lsb)) = self.prev {
			if lsb < prev_lsb && prev_lsb - lsb >= max / 2 {
				prev_msb.checked_add(max)
			} else if lsb > prev_lsb && lsb - prev_lsb > max / 2 {
				prev_msb.checked_sub(max)
			} else {
				Some(prev_msb)
			}
		} else {
			Some(0)
		}
		.ok_or(Error::Fit(i64::MAX))?;
		let poc = msb.checked_add(lsb).ok_or(Error::Fit(i64::MAX))?;
		if i32::try_from(msb).is_err() || i32::try_from(poc).is_err() {
			return Err(Error::Fit(poc));
		}
		let valid_for_prev_tid0_pic =
			nal.nuh_temporal_id() == 0 && !nal.type_.is_radl() && !nal.type_.is_rasl() && !nal.type_.is_slnr();
		let no_output_of_prior_pics_flag = if nal.type_.is_irap() && no_rasl_output_flag && !first_picture_in_bitstream
		{
			nal.type_.is_cra() || header.no_output_of_prior_pics_flag
		} else {
			false
		};
		let update = PocUpdate {
			prev: valid_for_prev_tid0_pic.then_some((msb, lsb)).or(self.prev),
			first_picture_in_bitstream: false,
			first_picture_after_eos: false,
		};
		Ok((
			PocOutput {
				pic_order_cnt_msb: msb,
				slice_pic_order_cnt_lsb: lsb,
				pic_order_cnt: poc,
				no_rasl_output_flag,
				no_output_of_prior_pics_flag,
				valid_for_prev_tid0_pic,
			},
			update,
		))
	}

	/// Commits a state transition previously returned by [`Self::derive`].
	pub fn commit(&mut self, update: PocUpdate) {
		self.prev = update.prev;
		self.first_picture_in_bitstream = update.first_picture_in_bitstream;
		self.first_picture_after_eos = update.first_picture_after_eos;
	}

	/// Discards picture state after a decoder reset.
	pub fn reset(&mut self) {
		self.prev = None;
		self.first_picture_in_bitstream = true;
		self.first_picture_after_eos = true;
	}

	/// Marks the next picture as following an end-of-sequence NAL unit.
	pub fn end_of_sequence(&mut self) {
		self.prev = None;
		self.first_picture_after_eos = true;
	}

	/// Marks the next picture as starting a new bitstream after an end-of-bitstream NAL unit.
	pub fn end_of_bitstream(&mut self) {
		self.prev = None;
		self.first_picture_in_bitstream = true;
	}

	/// Whether the next committed picture starts the bitstream.
	pub fn is_first_picture_in_bitstream(&self) -> bool {
		self.first_picture_in_bitstream
	}

	/// Whether the next committed picture follows an end-of-sequence NAL unit.
	pub fn is_first_picture_after_eos(&self) -> bool {
		self.first_picture_after_eos
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::NaluType;

	#[test]
	fn a_temporal_sub_layer_picture_does_not_hide_a_first_cra() {
		let mut tracker = PocTracker::default();
		let temporal = NaluHeader {
			type_: NaluType::TrailR,
			nuh_layer_id: 0,
			nuh_temporal_id_plus1: 2,
		};
		let header = SliceHeader::default();
		let (_, update) = tracker.derive(temporal, &header, &Sps::default()).unwrap();
		tracker.commit(update);

		let cra = NaluHeader {
			type_: NaluType::Cra,
			nuh_layer_id: 0,
			nuh_temporal_id_plus1: 2,
		};
		assert!(
			tracker
				.derive(cra, &header, &Sps::default())
				.unwrap()
				.0
				.no_rasl_output_flag
		);
	}
}
