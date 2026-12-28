//! Picture order count and access-unit framing helpers.

use super::bits::Error;
use super::nal::{NaluHeader, NaluType};
use super::slice::{Marking, Mmco, SliceHeader};
use super::sps::{PicOrderCnt, Sps};

/// Classifies the start of an Annex-B H.264 NAL unit.
///
/// The first result is whether the NAL starts a new access-unit picture or its
/// leading non-VCL data. The second result is whether it is a VCL slice. Only
/// the header bytes needed by clause 7.4.1.2.3 are inspected, so this helper is
/// suitable for an incremental splitter before parameter sets arrive.
pub fn au_boundary(nal: &[u8]) -> Result<(bool, bool), Error> {
	let Some(&header) = nal.first() else {
		return Err(Error::Eof);
	};
	if header & 0x80 != 0 {
		return Err(Error::Range);
	}
	let kind = header & 31;
	// Data partitions B and C open with slice_id, not first_mb_in_slice, and
	// therefore do not begin another picture.
	if matches!(kind, 3 | 4) {
		return Ok((false, false));
	}
	let slice = matches!(kind, 1 | 2 | 5);
	let first = if slice {
		let Some(&payload) = nal.get(1) else {
			return Err(Error::Eof);
		};
		payload & 0x80 != 0
	} else {
		matches!(kind, 6..=9 | 14..=18)
	};
	Ok((first, slice))
}

/// The fields clause 7.4.1.2.4 compares between primary H.264 pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureId {
	frame_num: u32,
	pps_id: u8,
	field_pic: bool,
	bottom_field: bool,
	reference: bool,
	pic_order_cnt_type: u8,
	pic_order_cnt_lsb: u32,
	delta_pic_order_cnt_bottom: i32,
	delta_pic_order_cnt: [i32; 2],
	idr: bool,
	idr_pic_id: Option<u32>,
}

impl PictureId {
	/// Builds the identity of a primary picture from its first slice.
	pub fn new(nal: NaluHeader, header: &SliceHeader, sps: &Sps) -> Self {
		Self {
			frame_num: header.frame_num,
			pps_id: header.pps_id,
			field_pic: header.field_pic,
			bottom_field: header.bottom_field,
			reference: nal.ref_idc != 0,
			pic_order_cnt_type: match sps.pic_order_cnt {
				PicOrderCnt::Lsb { .. } => 0,
				PicOrderCnt::Cycle { .. } => 1,
				PicOrderCnt::Decode => 2,
			},
			pic_order_cnt_lsb: header.pic_order_cnt_lsb,
			delta_pic_order_cnt_bottom: header.delta_pic_order_cnt_bottom,
			delta_pic_order_cnt: header.delta_pic_order_cnt,
			idr: nal.type_ == NaluType::SliceIdr,
			idr_pic_id: header.idr_pic_id,
		}
	}

	/// Returns whether two slices belong to the same primary picture.
	pub fn same_picture(&self, other: &Self) -> bool {
		self.frame_num == other.frame_num
			&& self.pps_id == other.pps_id
			&& self.field_pic == other.field_pic
			&& (!self.field_pic || !other.field_pic || self.bottom_field == other.bottom_field)
			&& self.reference == other.reference
			&& self.pic_order_cnt_type == other.pic_order_cnt_type
			&& (self.pic_order_cnt_type != 0
				|| (self.pic_order_cnt_lsb == other.pic_order_cnt_lsb
					&& self.delta_pic_order_cnt_bottom == other.delta_pic_order_cnt_bottom))
			&& (self.pic_order_cnt_type != 1 || self.delta_pic_order_cnt == other.delta_pic_order_cnt)
			&& self.idr == other.idr
			&& (!self.idr || !other.idr || self.idr_pic_id == other.idr_pic_id)
	}
}

/// The derived H.264 picture order counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocOutput {
	/// `TopFieldOrderCnt` from 8.2.1.
	pub top_field_order_cnt: i64,
	/// `BottomFieldOrderCnt` from 8.2.1.
	pub bottom_field_order_cnt: i64,
	/// The frame or field count used for presentation ordering.
	pub pic_order_cnt: i64,
	/// `PicOrderCntMsb` for type 0, or `FrameNumOffset` for types 1 and 2.
	pub msb_or_offset: i64,
	/// Whether memory-management operation 5 resets the following picture.
	pub mmco5: bool,
}

/// A state transition returned by [`PocTracker::derive`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PocUpdate {
	frame_num: u32,
	frame_offset: i64,
	ref_msb: i64,
	ref_lsb: i64,
	ref_top: i64,
	ref_mmco5: bool,
	mmco5: bool,
}

/// H.264 8.2.1 picture order state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PocTracker {
	frame_num: u32,
	frame_offset: i64,
	ref_msb: i64,
	ref_lsb: i64,
	ref_top: i64,
	ref_mmco5: bool,
	mmco5: bool,
}

impl PocTracker {
	/// Creates a tracker from the previous-picture state of an H.264 stream.
	pub fn seeded_h264(
		frame_num: u32,
		frame_offset: i64,
		prev_msb: i64,
		prev_lsb: i64,
		prev_top: i64,
		prev_mmco5: bool,
	) -> Self {
		Self {
			frame_num,
			frame_offset,
			ref_msb: prev_msb,
			ref_lsb: prev_lsb,
			ref_top: prev_top,
			ref_mmco5: prev_mmco5,
			mmco5: false,
		}
	}

	/// Derives a picture without changing this tracker.
	#[expect(clippy::arithmetic_side_effects, reason = "all POC arithmetic is checked")]
	pub fn derive(&self, nal: NaluHeader, header: &SliceHeader, sps: &Sps) -> Result<(PocOutput, PocUpdate), Error> {
		let idr = nal.type_ == NaluType::SliceIdr;
		let reference = nal.ref_idc != 0;
		let frame = i64::from(header.frame_num);
		let frame_offset = if idr || self.mmco5 {
			0
		} else if header.frame_num < self.frame_num {
			self.frame_offset
				.checked_add(
					1_i64
						.checked_shl(u32::from(sps.log2_max_frame_num))
						.ok_or(Error::Range)?,
				)
				.ok_or(Error::Range)?
		} else {
			self.frame_offset
		};

		let (top, bottom, msb_or_offset) = match &sps.pic_order_cnt {
			PicOrderCnt::Lsb { log2_max_lsb } => {
				let (prev_msb, prev_lsb) = if idr {
					(0, 0)
				} else if self.ref_mmco5 {
					(0, self.ref_top)
				} else {
					(self.ref_msb, self.ref_lsb)
				};
				let lsb = i64::from(header.pic_order_cnt_lsb);
				let max = 1_i64.checked_shl(u32::from(*log2_max_lsb)).ok_or(Error::Range)?;
				let msb = if lsb < prev_lsb && prev_lsb - lsb >= max / 2 {
					prev_msb.checked_add(max)
				} else if lsb > prev_lsb && lsb - prev_lsb > max / 2 {
					prev_msb.checked_sub(max)
				} else {
					Some(prev_msb)
				}
				.ok_or(Error::Range)?;
				let top = msb.checked_add(lsb).ok_or(Error::Range)?;
				let bottom = top
					.checked_add(i64::from(header.delta_pic_order_cnt_bottom))
					.ok_or(Error::Range)?;
				(top, bottom, msb)
			}
			PicOrderCnt::Decode => {
				let abs = frame_offset.checked_add(frame).ok_or(Error::Range)?;
				let top = if idr {
					0
				} else {
					abs.checked_mul(2)
						.and_then(|n| n.checked_sub(i64::from(!reference)))
						.ok_or(Error::Range)?
				};
				(top, top, frame_offset)
			}
			PicOrderCnt::Cycle {
				offset_for_non_ref_pic,
				offset_for_top_to_bottom_field,
				offset_for_ref_frame: offsets,
				..
			} => {
				let cycle = i64::try_from(offsets.len()).map_err(|_| Error::Range)?;
				let mut abs = frame_offset.checked_add(frame).ok_or(Error::Range)?;
				if cycle == 0 {
					abs = 0;
				}
				if !reference && abs > 0 {
					abs -= 1;
				}
				let mut expected = 0_i64;
				if abs > 0 {
					let sum = offsets
						.iter()
						.try_fold(0_i64, |sum, &value| sum.checked_add(i64::from(value)))
						.ok_or(Error::Range)?;
					expected = (abs - 1)
						.checked_div(cycle)
						.and_then(|n| n.checked_mul(sum))
						.ok_or(Error::Range)?;
					let end = usize::try_from((abs - 1) % cycle).map_err(|_| Error::Range)?;
					for &value in &offsets[..=end] {
						expected = expected.checked_add(i64::from(value)).ok_or(Error::Range)?;
					}
				}
				if !reference {
					expected = expected
						.checked_add(i64::from(*offset_for_non_ref_pic))
						.ok_or(Error::Range)?;
				}
				let top = expected
					.checked_add(i64::from(header.delta_pic_order_cnt[0]))
					.ok_or(Error::Range)?;
				let bottom = top
					.checked_add(i64::from(*offset_for_top_to_bottom_field))
					.and_then(|n| n.checked_add(i64::from(header.delta_pic_order_cnt[1])))
					.ok_or(Error::Range)?;
				(top, bottom, frame_offset)
			}
		};
		if i32::try_from(top).is_err() || i32::try_from(bottom).is_err() {
			return Err(Error::Range);
		}
		let pic = match (header.field_pic, header.bottom_field) {
			(false, _) => top.min(bottom),
			(true, false) => top,
			(true, true) => bottom,
		};
		let mmco5 =
			reference && matches!(header.marking, Some(Marking::Adaptive(ref ops)) if ops.contains(&Mmco::ForgetAll));
		let update = PocUpdate {
			frame_num: if mmco5 { 0 } else { header.frame_num },
			frame_offset: if mmco5 { 0 } else { frame_offset },
			ref_msb: if reference && !mmco5 {
				msb_or_offset
			} else if reference {
				0
			} else {
				self.ref_msb
			},
			ref_lsb: if reference {
				i64::from(header.pic_order_cnt_lsb)
			} else {
				self.ref_lsb
			},
			ref_top: if reference {
				top - if mmco5 { pic } else { 0 }
			} else {
				self.ref_top
			},
			ref_mmco5: if reference { mmco5 } else { self.ref_mmco5 },
			mmco5,
		};
		Ok((
			PocOutput {
				top_field_order_cnt: top,
				bottom_field_order_cnt: bottom,
				pic_order_cnt: pic,
				msb_or_offset,
				mmco5,
			},
			update,
		))
	}

	/// The frame-number offset used by the gap process (8.2.5.2).
	pub fn frame_num_offset(&self, max_frame_num: u32, frame_num: u32) -> Result<i64, Error> {
		if frame_num < self.frame_num {
			self.frame_offset
				.checked_add(i64::from(max_frame_num))
				.ok_or(Error::Range)
		} else {
			Ok(self.frame_offset)
		}
	}

	/// Derives the count of an inferred reference picture in a frame-number gap.
	pub fn inferred(pic_order_cnt: &PicOrderCnt, frame_offset: i64, frame_num: u32) -> Result<i32, Error> {
		let (top, bottom) = Self::inferred_fields(pic_order_cnt, frame_offset, frame_num)?;
		Ok(top.min(bottom))
	}

	/// Derives both field counts of an inferred reference picture in a frame-number gap.
	pub fn inferred_fields(
		pic_order_cnt: &PicOrderCnt,
		frame_offset: i64,
		frame_num: u32,
	) -> Result<(i32, i32), Error> {
		let frame = i64::from(frame_num);
		let (top, bottom) = match pic_order_cnt {
			PicOrderCnt::Lsb { .. } => return Ok((0, 0)),
			PicOrderCnt::Decode => {
				let count = frame_offset
					.checked_add(frame)
					.and_then(|value| value.checked_mul(2))
					.ok_or(Error::Range)?;
				(count, count)
			}
			PicOrderCnt::Cycle {
				offset_for_top_to_bottom_field,
				offset_for_ref_frame,
				..
			} => {
				let cycle = i64::try_from(offset_for_ref_frame.len()).map_err(|_| Error::Range)?;
				let abs = if cycle == 0 {
					0
				} else {
					frame_offset.checked_add(frame).ok_or(Error::Range)?
				};
				let mut expected = 0_i64;
				if abs > 0 {
					let sum = offset_for_ref_frame
						.iter()
						.try_fold(0_i64, |sum, &value| sum.checked_add(i64::from(value)))
						.ok_or(Error::Range)?;
					expected = (abs - 1)
						.checked_div(cycle)
						.and_then(|value| value.checked_mul(sum))
						.ok_or(Error::Range)?;
					let end = usize::try_from((abs - 1) % cycle).map_err(|_| Error::Range)?;
					for &value in &offset_for_ref_frame[..=end] {
						expected = expected.checked_add(i64::from(value)).ok_or(Error::Range)?;
					}
				}
				let top = expected;
				let bottom = top
					.checked_add(i64::from(*offset_for_top_to_bottom_field))
					.ok_or(Error::Range)?;
				(top, bottom)
			}
		};
		if i32::try_from(top).is_err() || i32::try_from(bottom).is_err() {
			return Err(Error::Range);
		}
		Ok((top as i32, bottom as i32))
	}

	/// Advances the previous-picture state over inferred gap pictures.
	pub fn advance_gap(&mut self, frame_num: u32, frame_offset: i64) {
		self.frame_num = frame_num;
		self.frame_offset = frame_offset;
		self.mmco5 = false;
	}

	/// Seeds the state used when joining at a recovery point.
	pub fn seed_join(&mut self, frame_num: u32, frame_offset: i64, pic_order_cnt_lsb: u32) {
		self.frame_num = frame_num;
		self.frame_offset = frame_offset;
		self.ref_msb = 0;
		self.ref_lsb = i64::from(pic_order_cnt_lsb);
		self.ref_top = 0;
		self.ref_mmco5 = false;
		self.mmco5 = false;
	}

	/// Commits a state transition previously returned by [`Self::derive`].
	pub fn commit(&mut self, update: PocUpdate) {
		self.frame_num = update.frame_num;
		self.frame_offset = update.frame_offset;
		self.ref_msb = update.ref_msb;
		self.ref_lsb = update.ref_lsb;
		self.ref_top = update.ref_top;
		self.ref_mmco5 = update.ref_mmco5;
		self.mmco5 = update.mmco5;
	}

	/// Discards all picture order state.
	pub fn reset(&mut self) {
		*self = Self::default();
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::syntax::{Level, Profile, SliceHeaderBuilder, SliceType, SpsBuilder};

	#[test]
	fn a_frame_number_gap_after_mmco5_keeps_the_wrap_offset() {
		let sps = SpsBuilder::new(Profile::Main, Level::L3)
			.resolution(64, 64)
			.pic_order_cnt(PicOrderCnt::Decode)
			.build()
			.unwrap();
		let pps = crate::syntax::PpsBuilder::new(&sps).build().unwrap();
		let idr = NaluHeader {
			ref_idc: 3,
			type_: NaluType::SliceIdr,
		};
		let p = NaluHeader {
			ref_idc: 3,
			type_: NaluType::Slice,
		};
		let idr_header = SliceHeaderBuilder::new(&sps, &pps, SliceType::I)
			.idr_pic_id(0)
			.build(idr)
			.unwrap();
		let mut tracker = PocTracker::default();
		let (_, update) = tracker.derive(idr, &idr_header, &sps).unwrap();
		tracker.commit(update);

		let mut reset_header = SliceHeaderBuilder::new(&sps, &pps, SliceType::P)
			.frame_num(1)
			.build(p)
			.unwrap();
		reset_header.marking = Some(Marking::Adaptive(vec![Mmco::ForgetAll]));
		let (_, update) = tracker.derive(p, &reset_header, &sps).unwrap();
		tracker.commit(update);

		tracker.advance_gap(15, 0);
		let wrapped = SliceHeaderBuilder::new(&sps, &pps, SliceType::P)
			.frame_num(0)
			.build(p)
			.unwrap();
		assert_eq!(tracker.derive(p, &wrapped, &sps).unwrap().0.pic_order_cnt, 32);
	}
}
