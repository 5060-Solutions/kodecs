//! The pitch comb filter shared by CELT's prefilter and postfilter.
//! Copyright (c) 2007-2008 CSIRO, 2007-2010 Xiph.Org Foundation, and 2008 Gregory Maxwell.
use super::OVERLAP;
use crate::api as generated;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Filter {
	pub period: usize,
	pub gain: f32,
	pub tapset: usize,
}

pub(super) fn comb_filter(
	buf: &mut [f32],
	at: usize,
	out: Option<&mut [f32]>,
	n: usize,
	old: Filter,
	new: Filter,
	window: Option<&[f32; OVERLAP]>,
) {
	let filter = |it: Filter| {
		let tapset = generated::Tapset::try_from(it.tapset as u8).expect("a tapset is below 3");
		generated::filter(it.period, it.gain, tapset)
	};
	let window = window.map(|it| generated::Window::try_from(it.as_slice()).expect("it has 120 weights"));
	let comb =
		generated::comb(generated::fade(filter(old), filter(new), window), at, n).expect("the past holds both periods");
	match out {
		Some(out) => generated::filter_into(buf, comb, out),
		None => generated::filter_in_place(buf, comb),
	}
	.expect("the slices hold the frame");
}
