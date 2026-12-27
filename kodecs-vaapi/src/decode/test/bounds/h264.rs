//! Sequence and picture boundaries on the asynchronous mock driver.

use super::{flushed, mocked, Synthetic, LSB};
use crate::codec::h264::picture::PictureData;
use crate::decode::{
	gap_pictures, gap_steps, pic_order_count, DecodeErrorKind, Decoder, Inner, PrevPicInfo, PrevReferencePicInfo, H264,
};
use crate::{Codec, VAEntrypoint};
use kodecs_h264::{
	Marking, Mmco, PicOrderCnt, Restriction,
	SliceType::{Si, I, P},
	Vui,
};

fn h264(decoder: &mut Decoder) -> &mut H264 {
	let Inner::H264(inner) = &mut decoder.inner else {
		unreachable!()
	};
	inner
}

fn marked(stream: &Synthetic, frame_num: u32, ops: Vec<Mmco>) -> Vec<u8> {
	let mut header = stream.header(P, frame_num);
	header.marking = Some(Marking::Adaptive(ops));
	stream.unit(&header, 3)
}

#[test]
fn failed_sequence_changes_keep_the_old_references_and_reorder_tail() {
	let (mut decoder, mock) = mocked(Codec::H264);
	let old = Synthetic::new(64, false, LSB);
	let new = Synthetic::new(128, false, PicOrderCnt::Decode);
	decoder.submit(&old.idr(), 0).unwrap();
	decoder.submit(&marked(&old, 1, vec![Mmco::MaxLong(1)]), 1).unwrap();

	// Refused during VA setup, then after switching to a fresh DPB, then
	// at vaEndPicture. No attempt may make the old sequence due early.
	mock.state().max_picture_width = Some(64);
	assert_eq!(decoder.submit(&new.idr(), 2).unwrap_err().kind, DecodeErrorKind::Limit);
	mock.state().max_picture_width = None;
	let missing = [new.parameter_sets(), new.inter(P, 2)].concat();
	assert_eq!(
		decoder.submit(&missing, 3).unwrap_err().kind,
		DecodeErrorKind::MissingReference
	);
	mock.state().refuse_pictures.push(VAEntrypoint::VAEntrypointVLD);
	let err = decoder.submit(&new.inter(I, 0), 4).unwrap_err();
	assert!(matches!(err.kind, DecodeErrorKind::Driver(_)));
	mock.state().refuse_pictures.clear();

	assert_eq!(mock.state().live_contexts(), 1);
	assert_eq!(mock.state().syncs, 2);
	assert!(decoder.receive(&mut Vec::new()).unwrap().is_none());
	let inner = h264(&mut decoder);
	assert_eq!(inner.sequence.as_ref().unwrap().format.coded, (64, 64));
	assert_eq!(inner.max_long_term_frame_idx_plus1, 1);
	assert_eq!(inner.prev_ref_pic_info.frame_num, 1);
	assert_eq!(inner.prev_pic_info.frame_num, 1);
	decoder.submit(&old.parameter_sets(), 5).unwrap();
	decoder.submit(&old.inter(P, 2), 6).unwrap();
	assert_eq!(h264(&mut decoder).dpb.entries().last().unwrap().pic.pic_order_cnt, 16);
	assert_eq!(flushed(&mut decoder), [0, 1, 6]);
}

#[test]
fn a_mid_picture_failure_rebuilds_h264_before_reusing_references() {
	let (mut decoder, mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	mock.state().refuse_renders = vec![VAEntrypoint::VAEntrypointVLD];
	decoder.submit(&stream.inter(P, 1), 1).unwrap_err();
	assert_eq!(mock.state().live_contexts(), 1, "the failed context is discarded");
	mock.state().refuse_renders.clear();
	decoder
		.submit(&stream.inter(P, 1), 1)
		.expect("the rebuilt context accepts the reference");
	drop(decoder);
	assert!(
		mock.state().terminated(),
		"recoverable context rebuild must release the old sequence"
	);
}

/// Everything is idle once the old context can go, so a rebuild that fails closes the session
/// without the leak an ambiguous sync needs.
#[test]
fn a_failed_h264_rebuild_closes_the_session_without_leaking() {
	let (mut decoder, mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	mock.state().refuse_pictures = vec![VAEntrypoint::VAEntrypointVLD];
	mock.state().fail_contexts = true;
	decoder.submit(&stream.inter(P, 1), 1).unwrap_err();
	assert_eq!(mock.state().live_contexts(), 0);
	mock.state().refuse_pictures.clear();
	mock.state().fail_contexts = false;
	let error = decoder.submit(&stream.idr(), 2).expect_err("the session is closed");
	assert!(format!("{error:#}").contains("poisoned"), "{error:#}");
	drop(decoder);
	assert!(mock.state().terminated(), "the display outlived the decoder");
}

#[test]
fn an_orphan_idr_does_not_resurrect_the_previous_idr() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	let mut header = stream.header(I, 0);
	header.idr_pic_id = Some(1);
	header.marking = Some(Marking::Idr(false, false));
	header.first_mb_in_slice = 1;
	let orphan = stream.unit(&header, 3);
	assert_eq!(decoder.submit(&orphan, 1).unwrap_err().kind, DecodeErrorKind::Malformed);
	assert!(h264(&mut decoder).dpb.is_empty());
	assert_eq!(
		decoder.submit(&stream.inter(P, 1), 2).unwrap_err().kind,
		DecodeErrorKind::MissingReference
	);
}

/// An IDR refused before its header is read whole still ends the sequence before it.
#[test]
fn an_undecodable_idr_slice_does_not_resurrect_the_previous_idr() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	let idr = stream.idr();
	decoder.submit(&idr, 0).unwrap();
	// A lone header byte, then one whose slice header names no stored PPS.
	for corrupt in [&[0, 0, 1, 0x65][..], &[0, 0, 1, 0x65, 0x88, 0x08, 0x80]] {
		decoder.submit(corrupt, 1).unwrap_err();
		assert!(h264(&mut decoder).dpb.is_empty());
		assert_eq!(
			decoder.submit(&stream.inter(P, 1), 2).unwrap_err().kind,
			DecodeErrorKind::MissingReference
		);
		assert_eq!(flushed(&mut decoder), [0], "the pictures before it are still output");
		decoder.submit(&idr, 0).unwrap();
	}
	// So does one of a slice type out of scope.
	let mut header = stream.header(I, 0);
	(header.slice_type, header.slice_type_raw) = (Si, Si as u8);
	header.idr_pic_id = Some(1);
	header.marking = Some(Marking::Idr(false, false));
	assert_eq!(
		decoder.submit(&stream.unit(&header, 3), 1).unwrap_err().kind,
		DecodeErrorKind::Unsupported
	);
	assert!(h264(&mut decoder).dpb.is_empty());
	assert_eq!(flushed(&mut decoder), [0]);
	decoder.submit(&idr, 0).unwrap();
	// A damaged non-IDR slice ends nothing.
	decoder.submit(&[0, 0, 1, 0x61], 1).unwrap_err();
	decoder.submit(&stream.inter(P, 1), 2).unwrap();
	assert_eq!(flushed(&mut decoder), [0, 2]);
}

/// The encoder that understated its reordering goes on doing so at its next resolution.
#[test]
fn learned_reorder_slack_survives_a_resize_but_not_a_flush() {
	let order = PicOrderCnt::Lsb { log2_max_lsb: 8 };
	let sequence = |width| {
		let mut stream = Synthetic::new(width, false, order.clone());
		stream.sps.max_num_ref_frames = 4;
		stream.sps.vui = Some(Vui {
			aspect_ratio: None,
			overscan_appropriate: None,
			video_signal: None,
			chroma_loc: None,
			timing: None,
			nal_hrd: None,
			vcl_hrd: None,
			low_delay_hrd: false,
			pic_struct_present: false,
			restriction: Some(Restriction {
				motion_vectors_over_pic_boundaries: true,
				max_bytes_per_pic_denom: 0,
				max_bits_per_mb_denom: 0,
				log2_max_mv_length_horizontal: 16,
				log2_max_mv_length_vertical: 16,
				max_num_reorder_frames: 0,
				max_dec_frame_buffering: 4,
			}),
		});
		stream
	};
	let picture = |stream: &Synthetic, slice_type, frame_num, lsb| {
		let mut header = stream.header(slice_type, frame_num);
		header.pic_order_cnt_lsb = lsb;
		stream.unit(&header, 3)
	};
	let due = |decoder: &mut Decoder| {
		let mut due = Vec::new();
		while let Some(frame) = decoder.receive(&mut Vec::new()).unwrap() {
			due.push(frame.timestamp);
		}
		due
	};
	let (mut decoder, _mock) = mocked(Codec::H264);
	let (old, new) = (sequence(64), sequence(128));
	decoder.submit(&old.idr(), 0).unwrap();
	decoder.submit(&picture(&old, P, 1, 16), 1).unwrap();
	assert_eq!(due(&mut decoder), [0, 1], "the SPS declares no reordering");
	decoder.submit(&picture(&old, P, 2, 8), 2).unwrap();
	assert_eq!(due(&mut decoder), [], "picture 2 belonged before 1, so one now waits");

	// Joins at an I picture, whose successor precedes it in display order.
	decoder.submit(&picture(&new, I, 0, 16), 3).unwrap();
	assert_eq!(due(&mut decoder), [2]);
	decoder.submit(&picture(&new, P, 1, 8), 4).unwrap();
	assert_eq!(due(&mut decoder), [4]);
	assert_eq!(flushed(&mut decoder), [3]);

	decoder.submit(&picture(&old, I, 0, 16), 5).unwrap();
	assert_eq!(due(&mut decoder), [5], "a flush forgets the slack");
}

/// C.4.4: no_output_of_prior_pics_flag discards the prior pictures at a new format as at any
/// other IDR, and only those not already due.
#[test]
fn a_format_changing_idr_honors_no_output_of_prior_pics() {
	for discard in [false, true] {
		let (mut decoder, _mock) = mocked(Codec::H264);
		let old = Synthetic::new(64, false, LSB);
		let new = Synthetic::new(128, false, LSB);
		decoder.submit(&old.idr(), 0).unwrap();
		decoder.submit(&old.inter(P, 1), 1).unwrap();
		let mut header = new.header(I, 0);
		header.idr_pic_id = Some(1);
		header.marking = Some(Marking::Idr(discard, false));
		decoder.submit(&new.unit(&header, 3), 2).unwrap();
		assert_eq!(h264(&mut decoder).sequence.as_ref().unwrap().format.coded, (128, 64));
		decoder.submit(&new.inter(P, 1), 3).unwrap();
		let expected: &[u64] = if discard { &[2, 3] } else { &[0, 1, 2, 3] };
		assert_eq!(flushed(&mut decoder), expected);
	}
}

#[test]
fn a_same_size_unsupported_sps_is_still_refused() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	let mut unsupported = Synthetic::new(64, false, LSB);
	unsupported.sps.frame_mbs_only = false;
	unsupported.pps = kodecs_h264::PpsBuilder::new(&unsupported.sps).build().unwrap();
	let error = decoder.submit(&unsupported.idr(), 1).unwrap_err();
	assert_eq!(error.kind, DecodeErrorKind::Unsupported);
}

#[test]
fn a_failed_idr_does_not_resurrect_the_previous_idr() {
	let (mut decoder, mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	mock.state().refuse_pictures.push(VAEntrypoint::VAEntrypointVLD);
	let err = decoder.submit(&stream.idr(), 1).unwrap_err();
	assert!(matches!(err.kind, DecodeErrorKind::Driver(_)));
	mock.state().refuse_pictures.clear();
	assert!(h264(&mut decoder).dpb.is_empty());
	assert_eq!(
		decoder.submit(&stream.inter(P, 1), 2).unwrap_err().kind,
		DecodeErrorKind::MissingReference
	);
	assert_eq!(flushed(&mut decoder), [0]);
}

#[test]
fn a_failed_mmco_list_rolls_back_both_marking_and_the_limit() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	let invalid = marked(
		&stream,
		1,
		vec![Mmco::MaxLong(1), Mmco::ForgetShort(0), Mmco::ForgetLong(0)],
	);
	assert_eq!(
		decoder.submit(&invalid, 1).unwrap_err().kind,
		DecodeErrorKind::MissingReference
	);
	assert_eq!(h264(&mut decoder).max_long_term_frame_idx_plus1, 0);
	decoder
		.submit(&stream.inter(P, 1), 2)
		.expect("the IDR is still a short-term reference");
	assert_eq!(flushed(&mut decoder), [0, 2]);
}

#[test]
fn mmco_three_and_six_obey_the_latest_limit_including_zero() {
	let stream = Synthetic::new(64, false, LSB);
	for promote in [Mmco::ShortToLong(0, 0), Mmco::CurrentToLong(0)] {
		let (mut decoder, _mock) = mocked(Codec::H264);
		decoder.submit(&stream.idr(), 0).unwrap();
		let fail = |decoder: &mut Decoder, frame_num, ops| {
			let err = decoder.submit(&marked(&stream, frame_num, ops), 10).unwrap_err();
			assert!(format!("{err:#}").contains("MaxLongTermFrameIdx"), "{err:#}");
		};
		fail(&mut decoder, 1, vec![promote]);
		fail(&mut decoder, 1, vec![Mmco::MaxLong(1), Mmco::CurrentToLong(1)]);
		decoder
			.submit(&marked(&stream, 1, vec![Mmco::MaxLong(1), promote]), 1)
			.unwrap();
		assert_eq!(h264(&mut decoder).dpb.long_term_refs_iter().count(), 1);
		decoder.submit(&marked(&stream, 2, vec![Mmco::MaxLong(0)]), 2).unwrap();
		fail(&mut decoder, 3, vec![promote]);
		assert_eq!(flushed(&mut decoder), [0, 1, 2]);
	}
}

#[test]
fn non_idr_joins_allow_a_prior_mmco_four() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, false, LSB);
	for _ in 0..2 {
		decoder.submit(&stream.inter(I, 0), 0).unwrap();
		decoder
			.submit(&marked(&stream, 1, vec![Mmco::CurrentToLong(0)]), 1)
			.unwrap();
		assert_eq!(h264(&mut decoder).dpb.long_term_refs_iter().count(), 1);
		assert_eq!(flushed(&mut decoder), [0, 1]);
	}
}

#[test]
fn only_continuations_of_the_first_picture_reach_the_driver() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let mut stream = Synthetic::new(64, false, LSB);
	stream.pps.bottom_field_pic_order_in_frame_present = true;
	decoder.submit(&stream.idr(), 0).unwrap();
	let first = stream.inter(P, 1);
	let mut second = stream.header(P, 1);
	second.first_mb_in_slice = 8;
	let orphan = stream.unit(&second, 3);
	assert_eq!(decoder.submit(&orphan, 1).unwrap_err().kind, DecodeErrorKind::Malformed);
	let mut reject = |second: Vec<u8>| {
		let err = decoder.submit(&[first.clone(), second].concat(), 2).unwrap_err();
		assert!(format!("{err:#}").contains("different picture"), "{err:#}");
	};
	let mut other = second.clone();
	other.frame_num += 1;
	reject(stream.unit(&other, 3));
	other = second.clone();
	other.pic_order_cnt_lsb += 1;
	reject(stream.unit(&other, 3));
	other = second.clone();
	other.delta_pic_order_cnt_bottom = 2;
	reject(stream.unit(&other, 3));
	other = second.clone();
	other.marking = Some(Marking::Adaptive(vec![Mmco::MaxLong(1)]));
	reject(stream.unit(&other, 3));
	other.marking = None;
	reject(stream.unit(&other, 0));
	let mut another = Synthetic::new(64, false, LSB);
	another.pps.id = 1;
	let mut pps = Vec::new();
	another.pps.write(3, &mut pps).unwrap();
	other = second.clone();
	other.pps_id = 1;
	reject([pps, another.unit(&other, 3)].concat());
	reject([stream.parameter_sets(), orphan].concat());
	// Different nonzero nal_ref_idc values still identify one picture.
	decoder.submit(&[first, stream.unit(&second, 1)].concat(), 3).unwrap();
	assert_eq!(flushed(&mut decoder), [0, 3]);
}

fn cycle(offsets: Vec<i32>) -> PicOrderCnt {
	PicOrderCnt::Cycle {
		delta_always_zero: false,
		offset_for_non_ref_pic: 0,
		offset_for_top_to_bottom_field: 0,
		offset_for_ref_frame: offsets,
	}
}

#[test]
fn idr_id_and_cycle_deltas_identify_a_picture() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let mut stream = Synthetic::new(64, false, cycle(vec![2]));
	stream.pps.bottom_field_pic_order_in_frame_present = true;
	let mut header = stream.header(I, 0);
	header.first_mb_in_slice = 8;
	header.idr_pic_id = Some(0);
	header.marking = Some(Marking::Idr(false, false));
	for (id, delta) in [(1, [0, 0]), (0, [2, 0]), (0, [0, 2])] {
		header.idr_pic_id = Some(id);
		header.delta_pic_order_cnt = delta;
		let continuation = stream.unit(&header, 3);
		let mut unit = stream.idr();
		unit.extend_from_slice(&continuation[stream.parameter_sets().len()..]);
		let err = decoder.submit(&unit, 0).unwrap_err();
		assert!(format!("{err:#}").contains("different picture"), "{err:#}");
	}
	assert!(flushed(&mut decoder).is_empty());
}

#[test]
fn a_repeated_frame_num_advances_past_the_whole_gap() {
	for order in [cycle(vec![2]), PicOrderCnt::Decode] {
		let (mut decoder, _mock) = mocked(Codec::H264);
		let stream = Synthetic::new(64, true, order);
		decoder.submit(&stream.inter(I, 14), 0).unwrap();
		decoder.submit(&stream.inter(I, 14), 1).unwrap();
		let inner = h264(&mut decoder);
		let refs: Vec<_> = inner
			.dpb
			.short_term_refs_iter()
			.map(|entry| (entry.pic.frame_num, entry.pic.frame_num_offset, entry.pic.pic_order_cnt))
			.collect();
		assert_eq!(refs, [(13, 16, 58), (14, 16, 60)]);
		assert_eq!(flushed(&mut decoder), [0, 1]);
	}
}

#[test]
fn an_overflow_anywhere_in_the_gap_preserves_the_idr() {
	// The second implied frame overflows, even when only later frames
	// with in-range counts would have survived in the reference window.
	for next in [3, 5] {
		let (mut decoder, _mock) = mocked(Codec::H264);
		let stream = Synthetic::new(64, true, cycle(vec![1 << 30, 1 << 30, -(1 << 30), -(1 << 30)]));
		decoder.submit(&stream.idr(), 0).unwrap();
		let err = decoder.submit(&stream.inter(P, next), 1).unwrap_err();
		assert!(format!("{err:#}").contains("picture order count overflows"), "{err:#}");
		let inner = h264(&mut decoder);
		assert_eq!(inner.prev_pic_info.frame_num, 0);
		assert_eq!(inner.prev_ref_pic_info.frame_num, 0);
		assert_eq!(inner.dpb.len(), 1);
		decoder.submit(&stream.inter(P, 1), 2).unwrap();
		assert_eq!(flushed(&mut decoder), [0, 2]);
	}
}

#[test]
fn type_zero_gaps_never_invent_an_lsb() {
	let (mut decoder, _mock) = mocked(Codec::H264);
	let stream = Synthetic::new(64, true, LSB);
	decoder.submit(&stream.idr(), 0).unwrap();
	let prev = &mut h264(&mut decoder).prev_ref_pic_info;
	prev.pic_order_cnt_msb = i32::MAX - 15;
	prev.pic_order_cnt_lsb = 14;
	// An inferred LSB of 0 would wrap and overflow. The coded LSB of 8 fits.
	decoder.submit(&stream.inter(I, 3), 1).unwrap();
	let inner = h264(&mut decoder);
	assert_eq!(inner.prev_ref_pic_info.pic_order_cnt_msb, i32::MAX - 15);
	assert_eq!(inner.prev_ref_pic_info.pic_order_cnt_lsb, 8);
}

#[test]
fn bounded_gap_calculation_matches_counting_every_frame() {
	let offsets = [2, -4, 6];
	let sps = Synthetic::new(64, true, cycle(offsets.to_vec())).sps;
	for before in 0..16 {
		for after in 0..16 {
			let prev_ref = PrevReferencePicInfo {
				frame_num: before,
				..Default::default()
			};
			let prev = PrevPicInfo {
				frame_num: before,
				..Default::default()
			};
			let inferred = gap_pictures(&prev_ref, prev, after, &sps).unwrap();
			let mut all = Vec::new();
			let mut poc = 0;
			for n in 1..=before + 15 {
				if n > before && n % 16 == after {
					break;
				}
				poc += offsets[(n as usize - 1) % offsets.len()];
				if n > before {
					all.push((n % 16, poc));
				}
			}
			let kept: Vec<_> = inferred.iter().map(|pic| (pic.frame_num, pic.pic_order_cnt)).collect();
			assert_eq!(kept, all[all.len().saturating_sub(2)..], "{before} to {after}");
		}
	}
}

/// Skipping the middle of a gap changes neither the references it leaves nor whether an order
/// count anywhere in it overflows.
#[test]
fn a_bounded_gap_walk_matches_the_full_walk() {
	const BIG: i32 = 1 << 24;
	let orders = [
		LSB,
		PicOrderCnt::Decode,
		cycle(vec![]),
		cycle(vec![2]),
		cycle(vec![i32::MAX]),
		cycle(vec![2, -4, 6]),
		// Each cycle climbs or falls, with its extreme inside the cycle rather than at its end.
		cycle(vec![3 * BIG, -2 * BIG]),
		cycle(vec![-3 * BIG, 2 * BIG]),
		cycle(vec![i32::MAX, 1, -1, -i32::MAX]),
		cycle((0..255).map(|i| (i % 7 - 3) * 1000).collect()),
	];
	let mut outcomes = [0; 2];
	for order in orders {
		// The full walk of a wider frame_num takes Miri minutes.
		for log2 in if cfg!(miri) { vec![5] } else { vec![4, 9, 16] } {
			let mut sps = Synthetic::new(64, true, order.clone()).sps;
			sps.log2_max_frame_num = log2;
			let modulus = 1 << log2;
			for (before, after) in [
				(0, 2),
				(0, modulus - 1),
				(5, 5),
				(modulus - 1, modulus - 2),
				(modulus / 2, 1),
			] {
				// The start of the stream, midway through type 2's range, and its last wrap.
				for frame_num_offset in [0, 1 << 29, (1 << 30) - modulus] {
					outcomes[usize::from(check_gap_walk(&sps, before, after, frame_num_offset))] += 1;
				}
			}
		}
	}
	assert!(outcomes.iter().all(|&count| count > 10), "{outcomes:?}");
}

/// Each length of gap ends at another place in the cycle, so some overflow only in their last
/// cycle, ahead of the references they leave.
#[test]
fn a_bounded_gap_walk_finds_an_overflow_only_the_last_cycle_has() {
	const BIG: i32 = 1 << 24;
	for offsets in [vec![100 * BIG, -99 * BIG, 0, 0], vec![-100 * BIG, 99 * BIG, 0, 0]] {
		let mut sps = Synthetic::new(64, true, cycle(offsets)).sps;
		sps.log2_max_frame_num = 6;
		let fits: Vec<_> = (45..60).map(|after| check_gap_walk(&sps, 0, after, 64)).collect();
		assert!(fits[0] && !fits[14], "{fits:?}");
	}
}

/// Checks the gap from `before` to `after` against [`walk_gap`], returning whether it fits.
fn check_gap_walk(sps: &kodecs_h264::Sps, before: u32, after: u32, frame_num_offset: u32) -> bool {
	let prev_ref = PrevReferencePicInfo {
		frame_num: before,
		..Default::default()
	};
	let prev = PrevPicInfo {
		frame_num: before,
		frame_num_offset,
		has_mmco_5: false,
	};
	let full = walk_gap(&prev_ref, prev, after, sps);
	let bounded = gap_pictures(&prev_ref, prev, after, sps).ok();
	assert_eq!(
		bounded.map(|pics| pics.iter().map(count).collect::<Vec<_>>()),
		full,
		"{:?} {before}+{frame_num_offset} to {after} of 2^{}",
		sps.pic_order_cnt,
		sps.log2_max_frame_num
	);
	full.is_some()
}

fn count(pic: &PictureData) -> [i64; 4] {
	[
		pic.frame_num.into(),
		pic.frame_num_offset.into(),
		pic.top_field_order_cnt.into(),
		pic.bottom_field_order_cnt.into(),
	]
}

/// The two references a gap leaves, visiting each of its frames, or `None` if any overflows.
fn walk_gap(
	prev_ref: &PrevReferencePicInfo,
	mut prev: PrevPicInfo,
	after: u32,
	sps: &kodecs_h264::Sps,
) -> Option<Vec<[i64; 4]>> {
	let modulus = 1 << sps.log2_max_frame_num;
	let mut all = Vec::new();
	let mut frame_num = (prev_ref.frame_num + 1) % modulus;
	while frame_num != after {
		let mut pic = PictureData::new_non_existing(frame_num);
		if !matches!(sps.pic_order_cnt, PicOrderCnt::Lsb { .. }) {
			pic_order_count(prev_ref, &mut prev, &mut pic, sps).ok()?;
			prev.fill(&pic);
		}
		all.push(count(&pic));
		frame_num = (frame_num + 1) % modulus;
	}
	Some(all.split_off(all.len().saturating_sub(2)))
}

/// A few bytes of slice header must not buy a walk of MaxFrameNum frames.
#[test]
fn a_gap_visits_at_most_two_cycles_and_the_references() {
	let missing = u32::from(u16::MAX);
	for (order, visited) in [
		(LSB, 2),
		(PicOrderCnt::Decode, 1 + 2),
		(cycle(vec![]), 1 + 2),
		(cycle(vec![0; 255]), 2 * 256),
	] {
		assert_eq!(gap_steps(&order, missing, missing - 2).count(), visited, "{order:?}");
	}
}
