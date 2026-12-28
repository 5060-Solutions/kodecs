// Copyright 2023 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

use kodecs_h265::{NaluType, PocOutput, Slice};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Reference {
	#[default]
	None,
	ShortTerm,
	LongTerm,
}

/// Data associated with an h.265 picture. Most fields are extracted from the
/// slice header and kept for future processing.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct PictureData {
	// Fields extracted from the slice header. These are the CamelCase
	// variables, unless noted otherwise.
	pub nalu_type: NaluType,
	pub no_rasl_output_flag: bool,
	pub pic_output_flag: bool,
	pub valid_for_prev_tid0_pic: bool,
	pub slice_pic_order_cnt_lsb: i32,
	pub pic_order_cnt_msb: i32,
	pub pic_order_cnt_val: i32,
	pub no_output_of_prior_pics_flag: bool,

	// Internal state.
	pub first_picture_after_eos: bool,
	reference: Reference,
	pub pic_latency_cnt: i32,
	pub needed_for_output: bool,
	pub short_term_ref_pic_set_size_bits: u32,
}

impl Default for PictureData {
	fn default() -> Self {
		Self {
			nalu_type: NaluType::TrailN,
			no_rasl_output_flag: false,
			pic_output_flag: false,
			valid_for_prev_tid0_pic: false,
			slice_pic_order_cnt_lsb: 0,
			pic_order_cnt_msb: 0,
			pic_order_cnt_val: 0,
			no_output_of_prior_pics_flag: false,
			first_picture_after_eos: false,
			reference: Reference::None,
			pic_latency_cnt: 0,
			needed_for_output: false,
			short_term_ref_pic_set_size_bits: 0,
		}
	}
}

impl PictureData {
	/// Instantiates a new `PictureData` from a slice and its checked POC output.
	pub(crate) fn new_from_poc(slice: &Slice, poc: PocOutput) -> Self {
		let hdr = &slice.header;
		Self {
			nalu_type: slice.nalu.header.type_,
			no_rasl_output_flag: poc.no_rasl_output_flag,
			no_output_of_prior_pics_flag: poc.no_output_of_prior_pics_flag,
			pic_output_flag: hdr.pic_output_flag,
			valid_for_prev_tid0_pic: poc.valid_for_prev_tid0_pic,
			slice_pic_order_cnt_lsb: i32::try_from(poc.slice_pic_order_cnt_lsb).expect("PocTracker bounds the LSB"),
			pic_order_cnt_msb: i32::try_from(poc.pic_order_cnt_msb).expect("PocTracker bounds the MSB"),
			pic_order_cnt_val: i32::try_from(poc.pic_order_cnt).expect("PocTracker bounds the POC"),
			first_picture_after_eos: false,
			reference: Default::default(),
			pic_latency_cnt: 0,
			needed_for_output: false,
			short_term_ref_pic_set_size_bits: hdr.st_rps_bits,
		}
	}

	/// Whether the current picture is a reference, either ShortTerm or LongTerm.
	pub fn is_ref(&self) -> bool {
		!matches!(self.reference, Reference::None)
	}

	pub fn set_reference(&mut self, reference: Reference) {
		tracing::debug!("Set reference of POC {} to {:?}", self.pic_order_cnt_val, reference);

		self.reference = reference;
	}

	pub fn reference(&self) -> &Reference {
		&self.reference
	}
}
