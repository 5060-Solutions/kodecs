//! Writes the CABAC macroblock layer (7.3.5) the decoder's parser reads.
//!
//! Every bin's probability depends on the bins before it in the slice, so one thread has to code them
//! in order. Which bins a macroblock takes depends only on its neighbours, so each row lists its
//! own ([`RowBins`]) wherever it is analysed, and a [`Writer`] then codes the rows from the top.

use std::ops::Range;

use super::MAX_MB_BITS;
use crate::decode::cabac::Cat;
use crate::decode::macroblock::{Kind, Mb, raster};
use crate::decode::tables::CABAC_INIT;
use crate::syntax::Error;
use crate::syntax::write::BitWriter;

/// `rangeTabLPS` (Table 9-33) by `pStateIdx`, `qCodIRangeIdx` 0's in the top byte. The decoder keeps
/// its own copies of these tables packed into a word a bin, and a test compares both.
#[rustfmt::skip]
const RANGE_LPS: [u32; 64] = [
	0x80b0_d0f0, 0x80a7_c5e3, 0x809e_bbd8, 0x7b96_b2cd, 0x748e_a9c3, 0x6f87_a0b9, 0x6980_98af, 0x647a_90a6,
	0x5f74_899e, 0x5a6e_8296, 0x5568_7b8e, 0x5163_7587, 0x4d5e_6f80, 0x4959_697a, 0x4555_6474, 0x4250_5f6e,
	0x3e4c_5a68, 0x3b48_5663, 0x3845_515e, 0x3541_4d59, 0x333e_4955, 0x303b_4550, 0x2e38_424c, 0x2b35_3f48,
	0x2932_3b45, 0x2730_3841, 0x252d_363e, 0x232b_333b, 0x2129_3038, 0x2027_2e35, 0x1e25_2b32, 0x1d23_2930,
	0x1b21_272d, 0x1a1f_252b, 0x181e_2329, 0x171c_2127, 0x161b_2025, 0x151a_1e23, 0x1418_1d21, 0x1317_1b1f,
	0x1216_1a1e, 0x1115_191c, 0x1014_171b, 0x0f13_1619, 0x0e12_1518, 0x0e11_1417, 0x0d10_1316, 0x0c0f_1215,
	0x0c0e_1114, 0x0b0e_1013, 0x0b0d_0f12, 0x0a0c_0f11, 0x0a0c_0e10, 0x090b_0d0f, 0x090b_0c0e, 0x080a_0c0e,
	0x0809_0b0d, 0x0709_0b0c, 0x0709_0a0c, 0x0708_0a0b, 0x0608_090b, 0x0607_090a, 0x0607_0809, 0x0202_0202,
];

/// `transIdxLPS` (Table 9-34) by `pStateIdx`. `transIdxMPS` counts up to 62.
#[rustfmt::skip]
const TRANS_LPS: [u8; 64] = [
	0, 0, 1, 2, 2, 4, 4, 5, 6, 7, 8, 9, 9, 11, 11, 12, 13, 13, 15, 15, 16, 16, 18, 18, 19, 19, 21, 21, 22, 22, 23, 24,
	24, 25, 26, 26, 27, 27, 28, 29, 29, 30, 30, 30, 31, 32, 32, 33, 33, 33, 34, 34, 35, 35, 35, 36, 36, 36, 37, 37, 37,
	38, 38, 63,
];

/// The context after each bin, by `pStateIdx << 1 | valMPS` (9.3.4.2).
const NEXT: [[u8; 2]; 128] = {
	let mut next = [[0; 2]; 128];
	let mut s = 0;
	while s < 128 {
		let (state, mps) = (s >> 1, s & 1);
		let up = if state < 62 { state + 1 } else { state };
		next[s][mps] = (up << 1 | mps) as u8;
		// An LPS in state 0 swaps which symbol is most probable.
		let flipped = if state == 0 { mps ^ 1 } else { mps };
		next[s][mps ^ 1] = TRANS_LPS[state] << 1 | flipped as u8;
		s += 1;
	}
	next
};

/// One entry of a row's list: a context's index over its bin, or up to 8 bypass bins.
type Op = u16;

/// The terminating bin's `ctxIdx`, which has no state.
const TERMINATE: usize = 276;
/// `end_of_slice_flag` of a macroblock another follows.
const MORE: Op = (TERMINATE as Op) << 1;
/// `mb_type`'s terminating bin of 1, then the next `I_PCM` macroblock's samples.
const PCM: Op = MORE | 1;
/// Marks bypass bins, whose count is in bits 8 to 11 and which fill the low byte.
const BYPASS: Op = 0x8000;

/// The most bits one entry takes, 8 bypass bins'. A context's bin takes at most 6, as the least LPS range is 6.
const MAX_OP_BITS: usize = 8;

/// `coded_block_flag`'s, the significance maps' and the levels' first contexts by
/// [`Cat`] (Tables 9-30 and 9-34).
const SIGNIFICANT: [usize; 5] = [105, 120, 134, 149, 152];
const LAST: [usize; 5] = [166, 181, 195, 210, 213];
const LEVEL: [usize; 5] = [227, 237, 247, 257, 266];

/// The bits past which a macroblock is smaller as `I_PCM`, whose samples take 3072 and whose
/// `mb_type` and alignment up to 24. This stays under [`MAX_MB_BITS`] by more than what a row's
/// own estimate of its contexts usually misses.
const PCM_BITS: usize = 3072 + 24;

/// The bins past which a macroblock is smaller as `I_PCM` in a picture with more bins than its bytes allow
/// (7.4.2.10): each 32 past 96 a macroblock take three more bytes of `cabac_zero_word`s, which large
/// levels, up to 14 bins of prefix each, reach at low QPs.
const PCM_BINS: usize = 96 + PCM_BITS * 32 / 24;

/// The contexts and `codIRange`, which between them say how many bits each bin takes.
#[derive(Debug, Clone)]
pub struct States {
	range: u32,
	/// Each context's `pStateIdx << 1 | valMPS`.
	contexts: [u8; TERMINATE],
}

impl States {
	/// The start of a P or an I slice at `SliceQPY` `qp` (9.3.1.1), with `cabac_init_idc` 0.
	pub fn new(p: bool, qp: i32) -> Self {
		let contexts = CABAC_INIT.map(|init| {
			let (m, n) = init[usize::from(p)];
			let pre = (((i32::from(m) * qp) >> 4) + i32::from(n)).clamp(1, 126) as u8;
			if pre <= 63 {
				(63 - pre) << 1
			} else {
				(pre - 64) << 1 | 1
			}
		});
		Self { range: 510, contexts }
	}

	/// Codes `bin` with context `i`, returning what `codILow` rises by and the bits it then shifts out
	/// (9.3.4.2).
	#[inline(always)]
	fn decision(&mut self, i: usize, bin: usize) -> (u32, u32) {
		let state = usize::from(self.contexts[i]) % 128;
		self.contexts[i] = NEXT[state][bin];
		let lps = RANGE_LPS[state >> 1] >> (24 - 8 * (self.range >> 6 & 3)) & 0xff;
		let mps = self.range - lps;
		let (low, range) = if bin == state & 1 { (0, mps) } else { (mps, lps) };
		(low, self.renormalise(range))
	}

	/// Codes a terminating bin of 0 (9.3.4.5), returning the bits it shifts out.
	#[inline(always)]
	fn more(&mut self) -> u32 {
		self.renormalise(self.range - 2)
	}

	#[inline(always)]
	fn renormalise(&mut self, range: u32) -> u32 {
		let shift = range.leading_zeros() - 23;
		self.range = range << shift;
		shift
	}

	/// The bits `bin` takes with context `i`, on average: the least probable symbol's probability falls
	/// evenly from a half in state 0 to 0.01875 in state 62 (9.3.1.2).
	pub fn entropy(&self, i: usize, bin: bool) -> f64 {
		let state = self.contexts[i];
		let least = 0.5 * (0.01875f64 / 0.5).powf(f64::from(state >> 1) / 63.0);
		-if bin == (state & 1 != 0) { 1.0 - least } else { least }.log2()
	}

	/// Codes `ops`, returning the bits they take.
	fn count(&mut self, ops: &[Op]) -> usize {
		let mut bits = 0;
		for &op in ops {
			bits += match op {
				MORE => self.more(),
				PCM => {
					self.range = 510;
					PCM_BITS as u32
				}
				BYPASS.. => u32::from(op >> 8 & 15),
				_ => self.decision(usize::from(op >> 1), usize::from(op & 1)).1,
			} as usize;
		}
		bits
	}
}

/// What a macroblock's contexts read of the ones left of and above it (9.3.3.1.1). The default is a
/// skipped one's.
#[derive(Debug, Clone, Copy, Default)]
pub struct Neighbour {
	coded: bool,
	i_nxn: bool,
	/// Whether `intra_chroma_pred_mode` isn't 0.
	chroma_mode: bool,
	/// `coded_block_pattern`, every block for `I_PCM`.
	cbp: u8,
	/// The `coded_block_flag`s of the luma DC, Cb DC, and Cr DC blocks from bit 0, of the luma blocks in
	/// raster order, and of Cb's then Cr's AC blocks.
	dc: u8,
	luma: u16,
	chroma: u8,
	/// Each quadrant's `Abs(mvd_l0)`, saturated.
	mvd: [[u8; 2]; 4],
}

impl Neighbour {
	/// Whether the macroblock is skipped.
	pub fn skipped(&self) -> bool {
		!self.coded
	}

	/// The increments of the contexts of the first bin of `mvd`'s components, for the partition between
	/// `left` and `above`, each with the `Abs(mvd)` there (9.3.3.1.1.7).
	fn mvd_contexts(left: [u8; 2], above: [u8; 2]) -> [usize; 2] {
		std::array::from_fn(|i| {
			let sum = u32::from(left[i]) + u32::from(above[i]);
			usize::from(sum > 2) + usize::from(sum > 32)
		})
	}

	/// [`mvd_contexts`](Self::mvd_contexts) of a macroblock's first partition, between `a` and `b`.
	pub fn first_mvd([a, b]: [Option<&Self>; 2]) -> [usize; 2] {
		let beside = |n: Option<&Self>, q: usize| n.map_or([0; 2], |n| n.mvd[q]);
		Self::mvd_contexts(beside(a, 1), beside(b, 2))
	}

	/// What `mb` leaves.
	pub fn new(mb: &Mb) -> Self {
		let flags = |total: &[u8]| {
			let flags = total.iter().enumerate();
			flags.fold(0u16, |flags, (i, &total)| flags | u16::from(total > 0) << i)
		};
		let (luma, chroma) = (flags(&mb.total[..16]), flags(&mb.total[16..]) as u8);
		let mut left = Self {
			coded: true,
			luma,
			chroma,
			cbp: mb.cbp,
			..Self::default()
		};
		match mb.kind {
			Kind::Skip => return Self::default(),
			Kind::Pcm => (left.cbp, left.dc) = (0x2f, 7),
			_ => {
				left.i_nxn = mb.kind == Kind::INxN;
				left.chroma_mode = mb.kind.intra() && mb.chroma_mode != 0;
				if matches!(mb.kind, Kind::I16x16(_)) {
					left.dc = u8::from(mb.dc != [0; 16]);
				}
				for (c, dc) in mb.chroma_dc.iter().enumerate() {
					left.dc |= u8::from(mb.cbp >> 4 != 0 && *dc != [0; 4]) << (c + 1);
				}
				for (quadrants, mvd) in parts(mb.kind).iter().zip(&mb.mvd[0]) {
					for &q in *quadrants {
						left.mvd[q] = mvd[0].map(|v| v.unsigned_abs().min(255) as u8);
					}
				}
			}
		}
		left
	}
}

/// The quadrants each partition of `kind` covers, none of an intra or skipped macroblock.
fn parts(kind: Kind) -> &'static [&'static [usize]] {
	match kind {
		Kind::Inter16x16 => &[&[0, 1, 2, 3]],
		Kind::Inter16x8 => &[&[0, 1], &[2, 3]],
		Kind::Inter8x16 => &[&[0, 2], &[1, 3]],
		Kind::Inter8x8 { .. } => &[&[0], &[1], &[2], &[3]],
		_ => &[],
	}
}

/// The bins of a row of macroblocks.
#[derive(Debug, Default)]
pub struct RowBins {
	ops: Vec<Op>,
	/// Each `I_PCM` macroblock's samples.
	pcm: Vec<[u8; 384]>,
	/// The macroblocks whose bits may pass [`MAX_MB_BITS`], as only the [`Writer`] can tell.
	large: Vec<Range<usize>>,
	/// The states after the first `counted` of `ops`, had the row started from those
	/// [`clear`](Self::clear) took.
	states: Option<States>,
	counted: usize,
}

impl RowBins {
	/// Empties the row, for one that starts from about `states`.
	pub fn clear(&mut self, states: States) {
		self.ops.clear();
		self.pcm.clear();
		self.large.clear();
		self.states = Some(states);
		self.counted = 0;
	}

	/// Adds the row's next macroblock, of a P slice if `p`, between its neighbours `a` and `b`. Fails with
	/// `Range`, adding nothing, on one likely to take more bits than `I_PCM`.
	pub fn push(&mut self, p: bool, [a, b]: [Option<&Neighbour>; 2], mb: &Mb) -> Result<(), Error> {
		let start = self.ops.len();
		if start > 0 {
			self.ops.push(MORE);
		}
		if p {
			let skip = mb.kind == Kind::Skip;
			self.decision(11 + count([a, b], |n| n.coded), skip);
			if skip {
				return Ok(());
			}
		}
		let layer = self.ops.len();
		self.layer(p, [a, b], mb)?;
		if (self.ops.len() - layer) * MAX_OP_BITS <= PCM_BITS || mb.kind == Kind::Pcm {
			return Ok(());
		}
		let states = self.states.as_mut().expect("cleared before the row's first macroblock");
		states.count(&self.ops[self.counted..start]);
		self.counted = start;
		let before = states.clone();
		states.count(&self.ops[start..layer]);
		let bins = bins(&self.ops[layer..]);
		if bins > PCM_BINS || states.count(&self.ops[layer..]) > PCM_BITS {
			*states = before;
			self.ops.truncate(start);
			return Err(Error::Range);
		}
		self.counted = self.ops.len();
		self.large.push(layer..self.ops.len());
		Ok(())
	}

	fn decision(&mut self, context: usize, bin: bool) {
		self.ops.push((context as Op) << 1 | Op::from(bin));
	}

	/// The low `count` bits of `value` as bypass bins, the highest first.
	fn bypass(&mut self, mut count: u32, value: u32) {
		while count > 0 {
			let n = count.min(8);
			count -= n;
			self.ops
				.push(BYPASS | (n as Op) << 8 | (value >> count & ((1 << n) - 1)) as Op);
		}
	}

	/// The k-th order Exp-Golomb suffix of a UEGk code (9.3.2.3), then the sign.
	fn suffix(&mut self, mut k: u32, value: u32, negative: bool) {
		let mut rest = value;
		while rest >= 1 << k {
			rest -= 1 << k;
			k += 1;
			self.bypass(1, 1);
		}
		self.bypass(1, 0);
		self.bypass(k, rest);
		self.bypass(1, negative.into());
	}

	/// `macroblock_layer()` of any macroblock [`cavlc::write`](super::cavlc::write) takes, at the
	/// slice's QP.
	fn layer(&mut self, p: bool, near: [Option<&Neighbour>; 2], mb: &Mb) -> Result<(), Error> {
		if p {
			self.decision(14, mb.kind.intra());
		}
		match mb.kind {
			Kind::INxN | Kind::I16x16(_) | Kind::Pcm => {
				// The contexts of an I slice's bins and of the suffix a P slice's are (Table 9-39).
				let (first, [luma, chroma, chroma2, high, low]) = if p {
					(17, [18, 19, 19, 20, 20])
				} else {
					(3 + count(near, |n| !n.i_nxn), [6, 7, 8, 9, 10])
				};
				self.decision(first, mb.kind != Kind::INxN);
				match mb.kind {
					Kind::Pcm => {
						self.ops.push(PCM);
						self.pcm.push(mb.pcm);
						return Ok(());
					}
					Kind::I16x16(mode) => {
						self.ops.push(MORE);
						self.decision(luma, mb.cbp & 15 != 0);
						self.decision(chroma, mb.cbp >> 4 != 0);
						if mb.cbp >> 4 != 0 {
							self.decision(chroma2, mb.cbp >> 4 == 2);
						}
						self.decision(high, mode & 2 != 0);
						self.decision(low, mode & 1 != 0);
					}
					_ => {
						for &rem in &mb.rem_modes {
							self.decision(68, rem < 0);
							for bit in 0..if rem < 0 { 0 } else { 3 } {
								self.decision(69, rem >> bit & 1 != 0);
							}
						}
					}
				}
				self.decision(64 + count(near, |n| n.chroma_mode), mb.chroma_mode > 0);
				for n in 1..mb.chroma_mode.saturating_add(1).min(3) {
					self.decision(67, mb.chroma_mode > n);
				}
			}
			Kind::Inter16x16 | Kind::Inter16x8 | Kind::Inter8x16 | Kind::Inter8x8 { ref0: false } if p => {
				self.motion(near, mb)?;
			}
			_ => return Err(Error::Unsupported),
		}
		let i16x16 = matches!(mb.kind, Kind::I16x16(_));
		if !i16x16 {
			self.cbp(near, mb.cbp);
		}
		if mb.cbp == 0 && !i16x16 {
			return Ok(());
		}
		// The slice has one QP, so every macroblock's mb_qp_delta, and the one before it that this takes its
		// context from, is 0.
		if mb.qp_delta != 0 {
			return Err(Error::Unsupported);
		}
		self.decision(60, false);
		self.residual(near, mb);
		Ok(())
	}

	/// `mb_type`, `sub_mb_type`, and `mvd_l0` of an inter macroblock with one reference.
	fn motion(&mut self, [a, b]: [Option<&Neighbour>; 2], mb: &Mb) -> Result<(), Error> {
		match mb.kind {
			Kind::Inter16x8 | Kind::Inter8x16 => {
				self.decision(15, true);
				self.decision(17, mb.kind == Kind::Inter16x8);
			}
			_ => {
				self.decision(15, false);
				self.decision(16, mb.kind != Kind::Inter16x16);
			}
		}
		let parts = parts(mb.kind);
		if parts.len() == 4 {
			// `P_L0_8x8`, the one `sub_mb_type` written.
			if mb.sub != [0; 4] {
				return Err(Error::Unsupported);
			}
			for _ in 0..4 {
				self.decision(21, true);
			}
		}
		let own = Neighbour::new(mb).mvd;
		let beside = |n: Option<&Neighbour>, q: usize| n.map_or([0; 2], |n| n.mvd[q]);
		for (quadrants, mvd) in parts.iter().zip(&mb.mvd[0]) {
			let q = quadrants[0];
			let left = if q % 2 == 1 { own[q - 1] } else { beside(a, q + 1) };
			let above = if q >= 2 { own[q - 2] } else { beside(b, q + 2) };
			let contexts = Neighbour::mvd_contexts(left, above);
			self.mvd(40, contexts[0], mvd[0][0]);
			self.mvd(47, contexts[1], mvd[0][1]);
		}
		Ok(())
	}

	/// A component of `mvd_l0`: UEG3 with a prefix of up to 9 (9.3.2.3).
	fn mvd(&mut self, first: usize, inc: usize, value: i32) {
		let size = value.unsigned_abs();
		self.decision(first + inc, size > 0);
		if size == 0 {
			return;
		}
		for n in 1..size.min(9) {
			self.decision(first + (n as usize + 2).min(6), true);
		}
		if size < 9 {
			self.decision(first + (size as usize + 2).min(6), false);
			self.bypass(1, (value < 0).into());
		} else {
			self.suffix(3, size - 9, value < 0);
		}
	}

	/// `coded_block_pattern`.
	fn cbp(&mut self, [a, b]: [Option<&Neighbour>; 2], cbp: u8) {
		let uncoded = |cbp: u8, b8: usize| cbp >> b8 & 1 == 0;
		for b8 in 0..4 {
			let left = if b8 % 2 == 1 {
				uncoded(cbp, b8 - 1)
			} else {
				a.is_some_and(|n| uncoded(n.cbp, b8 + 1))
			};
			let above = if b8 >= 2 {
				uncoded(cbp, b8 - 2)
			} else {
				b.is_some_and(|n| uncoded(n.cbp, b8 + 2))
			};
			self.decision(73 + usize::from(left) + 2 * usize::from(above), !uncoded(cbp, b8));
		}
		let chroma = cbp >> 4;
		self.decision(77 + weigh([a, b], |n| n.cbp >> 4 != 0), chroma != 0);
		if chroma != 0 {
			self.decision(81 + weigh([a, b], |n| n.cbp >> 4 == 2), chroma == 2);
		}
	}

	/// `residual()` (7.3.5.3).
	fn residual(&mut self, near: [Option<&Neighbour>; 2], mb: &Mb) {
		let i16x16 = matches!(mb.kind, Kind::I16x16(_));
		// An unavailable neighbour counts as coded for an intra macroblock and not for an inter one.
		let missing = mb.kind.intra();
		let flag = |n: Option<&Neighbour>, flag: &dyn Fn(&Neighbour) -> bool| usize::from(n.map_or(missing, flag));
		let dc = |bit: u8| {
			let [left, above] = near.map(|n| flag(n, &|n| n.dc >> bit & 1 != 0));
			left + 2 * above
		};
		if i16x16 {
			self.block(Cat::LumaDc, dc(0), &mb.dc);
		}
		let cat = if i16x16 { Cat::LumaAc } else { Cat::Luma };
		for (blk, levels) in mb.luma.iter().enumerate() {
			if mb.cbp & (1 << (blk / 4)) == 0 {
				continue;
			}
			let at = raster(blk);
			let left = if !at.is_multiple_of(4) {
				usize::from(mb.total[at - 1] > 0)
			} else {
				flag(near[0], &|n| n.luma >> (at + 3) & 1 != 0)
			};
			let above = if at >= 4 {
				usize::from(mb.total[at - 4] > 0)
			} else {
				flag(near[1], &|n| n.luma >> (at + 12) & 1 != 0)
			};
			self.block(cat, left + 2 * above, levels);
		}
		if mb.cbp >> 4 == 0 {
			return;
		}
		for (c, levels) in mb.chroma_dc.iter().enumerate() {
			let mut block = [0; 16];
			block[..4].copy_from_slice(levels);
			self.block(Cat::ChromaDc, dc(1 + c as u8), &block);
		}
		if mb.cbp >> 4 != 2 {
			return;
		}
		for (c, blocks) in mb.chroma_ac.iter().enumerate() {
			let own = |blk: usize| usize::from(mb.total[16 + 4 * c + blk] > 0);
			for (blk, levels) in blocks.iter().enumerate() {
				let left = if blk % 2 == 1 {
					own(blk - 1)
				} else {
					flag(near[0], &|n| n.chroma >> (4 * c + blk + 1) & 1 != 0)
				};
				let above = if blk >= 2 {
					own(blk - 2)
				} else {
					flag(near[1], &|n| n.chroma >> (4 * c + blk + 2) & 1 != 0)
				};
				self.block(Cat::ChromaAc, left + 2 * above, levels);
			}
		}
	}

	/// `residual_block_cabac()` (7.3.5.3.3) of the levels in scan order from the block's start, whose
	/// `coded_block_flag` has the increment `inc`.
	fn block(&mut self, cat: Cat, inc: usize, levels: &[i32; 16]) {
		let mut left = levels.iter().filter(|&&level| level != 0).count();
		let coded = left > 0;
		let c = cat as usize;
		self.decision(85 + 4 * c + inc, coded);
		if !coded {
			return;
		}
		let end = match cat {
			Cat::LumaDc | Cat::Luma => 15,
			Cat::LumaAc | Cat::ChromaAc => 14,
			Cat::ChromaDc => 3,
		};
		// The last position's level needs no flag, as the block has one.
		for (i, &level) in levels[..end].iter().enumerate() {
			self.decision(SIGNIFICANT[c] + i, level != 0);
			if level != 0 {
				left -= 1;
				self.decision(LAST[c] + i, left == 0);
				if left == 0 {
					break;
				}
			}
		}
		// The context of a level's first bin, 0 once one was over 1, and of the rest of its bins, which for
		// chroma DC stop one short, before chroma AC's (9.3.3.1.3).
		let (mut first, mut rest) = (1, 5);
		let limit = if cat == Cat::ChromaDc { 8 } else { 9 };
		for &level in levels.iter().rev().filter(|&&level| level != 0) {
			let size = level.unsigned_abs();
			self.decision(LEVEL[c] + first, size > 1);
			if size > 1 {
				for _ in 2..size.min(15) {
					self.decision(LEVEL[c] + rest, true);
				}
				if size < 15 {
					self.decision(LEVEL[c] + rest, false);
				}
				first = 0;
				rest = (rest + 1).min(limit);
			} else if first != 0 {
				first = (first + 1).min(4);
			}
			if size < 15 {
				self.bypass(1, (level < 0).into());
			} else {
				self.suffix(0, size - 15, level < 0);
			}
		}
	}
}

/// The bins of `ops`.
fn bins(ops: &[Op]) -> usize {
	let bypassed = |op: &Op| {
		if *op >= BYPASS {
			usize::from(op >> 8 & 15) - 1
		} else {
			0
		}
	};
	ops.len() + ops.iter().map(bypassed).sum::<usize>()
}

/// How many of the neighbours `test` holds for.
fn count(near: [Option<&Neighbour>; 2], test: impl Fn(&Neighbour) -> bool) -> usize {
	near.into_iter().flatten().filter(|n| test(n)).count()
}

/// 1 if `test` holds for the left neighbour, plus 2 if for the one above.
fn weigh([a, b]: [Option<&Neighbour>; 2], test: impl Fn(&Neighbour) -> bool) -> usize {
	usize::from(a.is_some_and(&test)) + 2 * usize::from(b.is_some_and(&test))
}

/// Codes a slice's rows (9.3.4).
pub struct Writer {
	/// The slice's RBSP, whole bytes that a carry may still raise.
	bytes: Vec<u8>,
	states: States,
	/// The bits not in `bytes` yet, the last 9 of them `codILow`'s, under a carry into `bytes`.
	low: u64,
	/// How many of them there are above `codILow`'s 9.
	pending: u32,
	/// `BinCountsInNALunits`.
	bins: u64,
	/// Whether a row was coded.
	started: bool,
}

/// A macroblock took more than [`MAX_MB_BITS`].
#[derive(Debug)]
pub struct Overflow;

impl Writer {
	/// The start of a slice after `header`, of a P slice if `p`, at `SliceQPY` `qp`.
	pub fn new(mut header: BitWriter, p: bool, qp: i32) -> Self {
		// cabac_alignment_one_bit
		while !header.byte_aligned() {
			header.bit(true);
		}
		Self {
			bytes: header.into_bytes(),
			states: States::new(p, qp),
			low: 0,
			pending: 0,
			bins: 0,
			started: false,
		}
	}

	/// The states the next row starts from.
	pub fn states(&self) -> States {
		let mut states = self.states.clone();
		if self.started {
			states.more();
		}
		states
	}

	/// The bits written so far.
	pub fn bits(&self) -> usize {
		8 * self.bytes.len() + self.pending as usize
	}

	/// Codes the next row.
	pub fn append(&mut self, row: &RowBins) -> Result<(), Overflow> {
		if self.started {
			self.code(&[MORE], &mut [].iter());
		}
		self.started = true;
		let mut pcm = row.pcm.iter();
		let mut done = 0;
		for large in &row.large {
			self.code(&row.ops[done..large.start], &mut pcm);
			let before = self.bits();
			self.code(&row.ops[large.clone()], &mut pcm);
			if self.bits() - before > MAX_MB_BITS {
				return Err(Overflow);
			}
			done = large.end;
		}
		self.code(&row.ops[done..], &mut pcm);
		Ok(())
	}

	fn code(&mut self, ops: &[Op], pcm: &mut std::slice::Iter<'_, [u8; 384]>) {
		for &op in ops {
			self.bins += 1;
			let shift = match op {
				MORE => self.states.more(),
				PCM => {
					self.flush();
					self.bytes
						.extend_from_slice(pcm.next().expect("the macroblock's samples"));
					continue;
				}
				BYPASS.. => {
					let count = u32::from(op >> 8 & 15);
					self.bins += u64::from(count) - 1;
					// Each bin doubles codILow, then adds codIRange if it is 1 (9.3.4.4).
					self.low <<= count;
					self.low += u64::from(self.states.range) * u64::from(op & 0xff);
					self.pending += count;
					0
				}
				_ => {
					let (low, shift) = self.states.decision(usize::from(op >> 1), usize::from(op & 1));
					self.low += u64::from(low);
					shift
				}
			};
			self.low <<= shift;
			self.pending += shift;
			if self.pending >= 40 {
				self.drain(5);
			}
		}
	}

	/// Moves the first `count` pending bytes out, carrying into those before them.
	fn drain(&mut self, count: u32) {
		self.pending -= 8 * count;
		let keep = 9 + self.pending;
		let out = self.low >> keep;
		self.low &= (1 << keep) - 1;
		if out >> (8 * count) != 0 {
			for byte in self.bytes.iter_mut().rev() {
				*byte = byte.wrapping_add(1);
				if *byte != 0 {
					break;
				}
			}
		}
		self.bytes.extend_from_slice(&out.to_be_bytes()[8 - count as usize..]);
	}

	/// Codes a terminating bin of 1, ending on a set bit (9.3.4.5), then zeros to the byte's end, and
	/// restarts the engine.
	fn flush(&mut self) {
		self.low += u64::from(self.states.range - 2);
		// The bits left are codILow's first 9 once codIRange, now 2, shifts by 7, the last of them set.
		self.low = (self.low | 1) << 9;
		self.pending += 9;
		let odd = self.pending % 8;
		if odd != 0 {
			self.low <<= 8 - odd;
			self.pending += 8 - odd;
		}
		self.drain(self.pending / 8);
		self.states.range = 510;
		self.low = 0;
	}

	/// Ends the slice, returning its RBSP and the bins it holds.
	pub fn finish(mut self) -> (Vec<u8>, u64) {
		self.bins += 1;
		self.flush();
		(self.bytes, self.bins)
	}
}

/// How many `cabac_zero_word`s follow a picture of `macroblocks` coded with `bins` in a NAL unit of `bytes`, so a
/// decoder's work stays in proportion to its bytes (7.4.2.10 and 9.3.4.6).
pub fn zero_words(bins: u64, macroblocks: u64, bytes: u64) -> u64 {
	let needed = (3 * (32 * bins).saturating_sub(3072 * macroblocks)).div_ceil(1024);
	needed.saturating_sub(bytes).div_ceil(3)
}

#[cfg(test)]
mod test;
