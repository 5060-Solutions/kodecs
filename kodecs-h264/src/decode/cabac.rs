//! The CABAC arithmetic decoding engine (9.3.1.2, 9.3.3.2), its context variables (9.3.1.1),
//! and the binarizations that need no neighbouring macroblocks (9.3.2).

use super::macroblock::{MVD_MAX, MVD_MIN};
use super::tables::{CABAC_INIT, CABAC_INIT_8X8, LAST_8X8, SIGNIFICANT_8X8, ZIGZAG_8X8};
use crate::api::{Context, Engine as Registers, Terminated};
use crate::syntax::Error;
use std::hint::select_unpredictable;

impl<'a> Terminated<'a> {
	#[inline]
	fn active(&mut self) -> &mut Registers<'a> {
		match self {
			Self::Next(engine) => engine,
			Self::End(_) => unreachable!("no bins after a terminating one"),
		}
	}
}

/// The state index of ctxIdx 399. The terminating bin (276) has no state, and 277 to 398
/// belong to field-coded pictures, so ctxIdx 399 to 435 follow 0 to 275 directly.
const TRANSFORM_8X8: usize = CABAC_INIT.len();
const CONTEXTS: usize = TRANSFORM_8X8 + CABAC_INIT_8X8.len();

/// `ctxBlockCat` (Table 9-32): which kind of residual block a coefficient belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cat {
	/// Intra 16x16 luma DC.
	LumaDc = 0,
	/// Intra 16x16 luma AC.
	LumaAc = 1,
	/// A luma 4x4 block of any other macroblock.
	Luma = 2,
	/// 4:2:0 chroma DC.
	ChromaDc = 3,
	/// Chroma AC.
	ChromaAc = 4,
}

impl Cat {
	/// `maxNumCoeff`.
	fn max(self) -> usize {
		match self {
			Cat::LumaDc | Cat::Luma => 16,
			Cat::LumaAc | Cat::ChromaAc => 15,
			Cat::ChromaDc => 4,
		}
	}
}

/// `ctxIdxBlockCatOffset` of the significance maps and `coeff_abs_level_minus1` (Table 9-30), by
/// `ctxBlockCat`. `coded_block_flag`'s is 4 a category.
const MAP_OFFSET: [usize; 5] = [0, 15, 29, 44, 47];
const LEVEL_OFFSET: [usize; 5] = [0, 10, 20, 30, 39];

/// The largest coefficient magnitude an 8-bit stream may code: levels lie within
/// `-2^(7 + BitDepth)..2^(7 + BitDepth)` (7.4.5.3.3).
const MAX_LEVEL: i32 = 1 << 15;

/// After a terminating one only the bit count remains, for I_PCM or the slice's stop bit.
pub struct Engine<'a> {
	data: &'a [u8],
	arith: Terminated<'a>,
	ctx: [Context; CONTEXTS],
}

/// What an [`Engine`] keeps between pieces of its slice's data: everything but the data, and the
/// bits loaded past those it consumed.
#[derive(Clone)]
pub struct State {
	consumed: u64,
	/// `codIOffset`.
	offset: u64,
	/// `codIRange`.
	range: u64,
	ctx: [Context; CONTEXTS],
}

impl<'a> Engine<'a> {
	/// Initialises the contexts for a slice (9.3.1.1), column 0 of [`CABAC_INIT`] for I slices
	/// and `1 + cabac_init_idc` otherwise, at `SliceQPY` `qp`, and the engine at byte `at` of
	/// `data`, the first after `cabac_alignment_one_bit`. The PPS enables the 8x8 contexts.
	pub fn new(data: &'a [u8], at: usize, column: usize, qp: i32, transform_8x8: bool) -> Result<Self, Error> {
		let qp = qp.clamp(0, 51);
		let mut ctx = [Context::new(0); CONTEXTS];
		let high = if transform_8x8 { &CABAC_INIT_8X8[..] } else { &[] };
		for (state, init) in ctx.iter_mut().zip(CABAC_INIT.iter().chain(high)) {
			let (m, n) = init[column];
			let pre = (((i32::from(m) * qp) >> 4) + i32::from(n)).clamp(1, 126);
			*state = Context::new(if pre <= 63 {
				((63 - pre) << 1) as u8
			} else {
				(((pre - 64) << 1) | 1) as u8
			});
		}
		Ok(Self {
			data,
			arith: Terminated::Next(Registers::start(data, at).ok_or(Error::Range)?),
			ctx,
		})
	}

	/// Resumes an engine over `data`, which holds at least the bits `state` consumed: what it
	/// decodes from here on depends only on `data`, not on how much of it had arrived before.
	pub fn resume(data: &'a [u8], state: State) -> Self {
		Self {
			data,
			arith: Terminated::Next(
				Registers::resume(data, state.consumed, state.offset, state.range).expect("saved live CABAC registers"),
			),
			ctx: state.ctx,
		}
	}

	/// What to [`resume`](Self::resume) from.
	pub fn save(&self) -> State {
		let Terminated::Next(engine) = &self.arith else {
			unreachable!("only live registers can resume")
		};
		State {
			consumed: engine.consumed(),
			offset: engine.offset(),
			range: engine.range(),
			ctx: self.ctx,
		}
	}

	/// The stream bits consumed, counting `codIOffset`'s.
	pub fn consumed(&self) -> u64 {
		match &self.arith {
			Terminated::Next(engine) => engine.consumed(),
			Terminated::End(bits) => *bits,
		}
	}

	/// Fails once the engine has read past the slice's data, which it fills with zeros, so a
	/// truncated slice stops at the macroblock that ran out instead of at its end.
	pub fn check_eof(&self) -> Result<(), Error> {
		if self.consumed() > self.data.len() as u64 * 8 {
			return Err(Error::Eof);
		}
		Ok(())
	}

	/// `DecodeDecision` (9.3.3.2.1) with context `i`.
	#[inline]
	pub fn decision(&mut self, i: usize) -> bool {
		self.arith.active().decision(&mut self.ctx[i])
	}

	/// `DecodeTerminate` (9.3.3.2.4).
	pub fn terminate(&mut self) -> bool {
		let Terminated::Next(engine) = std::mem::replace(&mut self.arith, Terminated::End(0)) else {
			unreachable!("engine already terminated")
		};
		self.arith = engine.terminate();
		matches!(self.arith, Terminated::End(_))
	}

	/// Reads an `I_PCM` macroblock's samples after its `mb_type` terminated the engine: the
	/// `pcm_alignment_zero_bit`s, the 384 samples, then the engine restarts after them
	/// (9.3.1.2).
	pub fn pcm(&mut self, samples: &mut [u8; 384]) -> Result<(), Error> {
		let at = usize::try_from(self.consumed()).map_err(|_| Error::Eof)?;
		let start = at.div_ceil(8);
		if !at.is_multiple_of(8) {
			let byte = self.data.get(at / 8).copied().ok_or(Error::Eof)?;
			if byte & (0xff >> (at % 8)) != 0 {
				return Err(Error::Range);
			}
		}
		let bytes = self.data.get(start..start + 384).ok_or(Error::Eof)?;
		samples.copy_from_slice(bytes);
		self.arith = Terminated::Next(Registers::start(self.data, start + 384).ok_or(Error::Range)?);
		Ok(())
	}

	/// Checks that `end_of_slice_flag`'s terminating bin read the RBSP's stop bit, or a bit
	/// before it in the same byte, so the slice data is neither cut short nor followed by more.
	///
	/// 9.3.3.2.4 makes the last bit the engine reads the stop bit, but x264 flushes its
	/// arithmetic coder to a byte boundary, ending on the stop bit up to 7 bits later, which
	/// FFmpeg and other decoders read past.
	pub fn finish(data: &[u8], consumed: u64) -> Result<(), Error> {
		let last = data.iter().rposition(|&b| b != 0).ok_or(Error::NoStopBit)?;
		let stop = last * 8 + 7 - data[last].trailing_zeros() as usize;
		// codIOffset alone takes 9 bits.
		let consumed = usize::try_from(consumed).map_err(|_| Error::Eof)?;
		if consumed > stop + 1 || stop / 8 != (consumed - 1) / 8 {
			return Err(Error::Range);
		}
		Ok(())
	}

	/// A unary or truncated unary value from bins at contexts `first`, then `rest` from the
	/// second bin on: at most `max` ones (the TU code of `max` has no closing zero), and an
	/// error past `limit` ones for an unbounded code.
	fn unary(&mut self, first: usize, rest: impl Fn(u32) -> usize, max: u32) -> u32 {
		if !self.decision(first) {
			return 0;
		}
		let mut n = 1;
		while n < max && self.decision(rest(n)) {
			n += 1;
		}
		n
	}

	/// `mb_type` of an I slice (Table 9-26), or its suffix in a P or B slice, with `offset` 3,
	/// 17, or 32 and, in an I slice, the first bin's increment `inc`. Returns 0 for `I_NxN`,
	/// 1 to 24 for Intra 16x16, and 25 for `I_PCM`.
	pub fn mb_type_i(&mut self, offset: usize, inc: usize) -> u32 {
		let i_slice = offset == 3;
		if !self.decision(offset + if i_slice { inc } else { 0 }) {
			return 0;
		}
		if self.terminate() {
			return 25;
		}
		// The contexts of the luma bin, the two chroma bins, and the two prediction mode bins,
		// which keep their contexts whether or not the second chroma bin is present (Tables 9-29
		// and 9-31).
		let (luma, chroma, chroma2, pred0, pred1) = if i_slice { (3, 4, 5, 6, 7) } else { (1, 2, 2, 3, 3) };
		let luma = u32::from(self.decision(offset + luma));
		let mut chroma_cbp = 0;
		if self.decision(offset + chroma) {
			chroma_cbp = 1 + u32::from(self.decision(offset + chroma2));
		}
		let high = u32::from(self.decision(offset + pred0));
		let low = u32::from(self.decision(offset + pred1));
		1 + (2 * high + low) + 4 * chroma_cbp + 12 * luma
	}

	/// The prefix of `mb_type` in a P slice (Table 9-27): `Some` of 0 to 3 for an inter type,
	/// `None` for an intra one, whose suffix follows.
	pub fn mb_type_p(&mut self) -> Option<u32> {
		if self.decision(14) {
			return None;
		}
		Some(if self.decision(15) {
			if self.decision(17) { 1 } else { 2 }
		} else if self.decision(16) {
			3
		} else {
			0
		})
	}

	/// The prefix of `mb_type` in a B slice (Table 9-27) with first-bin increment `inc`:
	/// `Some` of 0 to 22 for an inter type, `None` for an intra one, whose suffix follows.
	pub fn mb_type_b(&mut self, inc: usize) -> Option<u32> {
		if !self.decision(27 + inc) {
			return Some(0);
		}
		if !self.decision(30) {
			return Some(1 + u32::from(self.decision(32)));
		}
		let b2 = self.decision(31);
		let b3 = u32::from(self.decision(32));
		let b4 = u32::from(self.decision(32));
		let b5 = u32::from(self.decision(32));
		if !b2 {
			return Some(3 + (b3 << 2 | b4 << 1 | b5));
		}
		if b3 == 0 {
			let b6 = u32::from(self.decision(32));
			return Some(12 + (b4 << 2 | b5 << 1 | b6));
		}
		match (b4, b5) {
			(1, 1) => Some(22),
			(1, 0) => Some(11),
			(0, 1) => None,
			_ => Some(20 + u32::from(self.decision(32))),
		}
	}

	/// `sub_mb_type` in a P slice (Table 9-28).
	pub fn sub_mb_type_p(&mut self) -> u8 {
		if self.decision(21) {
			0
		} else if !self.decision(22) {
			1
		} else if self.decision(23) {
			2
		} else {
			3
		}
	}

	/// `sub_mb_type` in a B slice (Table 9-28).
	pub fn sub_mb_type_b(&mut self) -> u8 {
		if !self.decision(36) {
			return 0;
		}
		if !self.decision(37) {
			return 1 + u8::from(self.decision(39));
		}
		if !self.decision(38) {
			let b3 = u8::from(self.decision(39));
			let b4 = u8::from(self.decision(39));
			return 3 + (b3 << 1 | b4);
		}
		if !self.decision(39) {
			let b4 = u8::from(self.decision(39));
			let b5 = u8::from(self.decision(39));
			return 7 + (b4 << 1 | b5);
		}
		11 + u8::from(self.decision(39))
	}

	/// `ref_idx_lX` (U binarization) with first-bin increment `inc`, which must stay below
	/// `active`.
	pub fn ref_idx(&mut self, inc: usize, active: u8) -> Result<u8, Error> {
		let max = u32::from(active.max(1));
		// One more one than the list allows marks the value out of range.
		let v = self.unary(54 + inc, |n| if n == 1 { 58 } else { 59 }, max);
		if v >= max {
			return Err(Error::Range);
		}
		Ok(v as u8)
	}

	/// One `mvd_lX` component (UEG3, signed, uCoff 9), `offset` 40 for horizontal and 47 for
	/// vertical, with first-bin increment `inc`.
	pub fn mvd(&mut self, offset: usize, inc: usize) -> Result<i32, Error> {
		let arith = self.arith.active();
		let ctx: &mut [Context; 7] = self.ctx[offset..].first_chunk_mut().expect("seven contexts");
		if !arith.decision(&mut ctx[inc]) {
			return Ok(0);
		}
		let mut abs = 1;
		while abs < 9 && arith.decision(&mut ctx[(abs + 2).min(6)]) {
			abs += 1;
		}
		let mut abs = abs as i32;
		if abs == 9 {
			abs += arith.exp_golomb(3).ok_or(Error::Range)? as i32;
		}
		let v = select_unpredictable(arith.bypass(), -abs, abs);
		if !(MVD_MIN..=MVD_MAX).contains(&v) {
			return Err(Error::Range);
		}
		Ok(v)
	}

	/// `mb_qp_delta` with first-bin increment `inc`: the U binarization of Table 9-3's mapping,
	/// within -26..=25 (7.4.5).
	pub fn qp_delta(&mut self, inc: usize) -> Result<i32, Error> {
		let mapped = self.unary(60 + inc, |n| if n == 1 { 62 } else { 63 }, 53);
		// 51 maps to +26 and 52 to -26.
		if mapped > 52 || mapped == 51 {
			return Err(Error::Range);
		}
		let k = mapped as i32;
		Ok(if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) })
	}

	/// The Intra 4x4 or 8x8 prediction mode syntax, returning -1 for the predicted mode.
	pub fn intra_nxn_mode(&mut self) -> i8 {
		if self.decision(68) {
			return -1;
		}
		let mut rem = 0;
		for bit in 0..3 {
			rem |= i8::from(self.decision(69)) << bit;
		}
		rem
	}

	/// `intra_chroma_pred_mode` (TU, cMax 3) with first-bin increment `inc`.
	pub fn chroma_mode(&mut self, inc: usize) -> u8 {
		self.unary(64 + inc, |_| 67, 3) as u8
	}

	/// The luma half of `coded_block_pattern`: bin `b8`'s increment comes from `inc`, given the
	/// bins decoded so far.
	pub fn cbp_luma(&mut self, inc: impl Fn(usize, u8) -> usize) -> u8 {
		let mut cbp = 0u8;
		for b8 in 0..4 {
			cbp |= u8::from(self.decision(73 + inc(b8, cbp))) << b8;
		}
		cbp
	}

	/// The chroma half of `coded_block_pattern` (TU, cMax 2), with each bin's increment from the
	/// neighbours, `inc[bin]`.
	pub fn cbp_chroma(&mut self, inc: [usize; 2]) -> u8 {
		if !self.decision(77 + inc[0]) {
			return 0;
		}
		1 + u8::from(self.decision(77 + 4 + inc[1]))
	}

	/// `mb_skip_flag` with increment `inc`, `offset` 11 in P slices and 24 in B slices.
	pub fn skip(&mut self, offset: usize, inc: usize) -> bool {
		self.decision(offset + inc)
	}

	/// `transform_size_8x8_flag`, with increment `inc` from the two neighbours.
	pub fn transform_8x8(&mut self, inc: usize) -> bool {
		self.decision(TRANSFORM_8X8 + inc)
	}

	/// `coded_block_flag` of a block of `cat`, with increment `inc` (9.3.3.1.1.9).
	#[inline]
	pub fn coded(&mut self, cat: Cat, inc: usize) -> bool {
		self.decision(85 + 4 * cat as usize + inc)
	}

	/// The rest of `residual_block_cabac()` (7.3.5.3.3) of `cat`, for a block whose
	/// [`coded_block_flag`](Self::coded) is 1, writing the coefficients in scan order to the start of
	/// `coeff`, which the caller zeroed, and returning how many are non-zero.
	pub fn residual(&mut self, cat: Cat, coeff: &mut [i32; 16]) -> Result<u8, Error> {
		let arith = self.arith.active();
		let c = cat as usize;
		let (sig, last) = (105 + MAP_OFFSET[c], 166 + MAP_OFFSET[c]);
		let mut found = Positions::<16>::new();
		let (low, high) = self.ctx.split_at_mut(last);
		let end = cat.max() - 1;
		let contexts = low[sig..sig + end].iter_mut().zip(&mut high[..end]);
		let ended = contexts.enumerate().any(|(i, (significant, last))| {
			arith.decision(significant) && {
				found.push(i as u8);
				arith.decision(last)
			}
		});
		if !ended {
			found.push(end as u8);
		}
		self.levels(&found, 227 + LEVEL_OFFSET[c], cat == Cat::ChromaDc, coeff)
	}

	/// Luma 8x8 residual, whose `coded_block_flag` is inferred to be 1 in 4:2:0 (7.3.5.3.3), into
	/// `coeff` in raster order, which the caller zeroed.
	pub fn residual8x8(&mut self, coeff: &mut [i32; 64]) -> Result<(), Error> {
		let arith = self.arith.active();
		let mut found = Positions::<64>::new();
		let contexts: &mut [Context; 32] = self.ctx[TRANSFORM_8X8 + 3..]
			.first_chunk_mut()
			.expect("the 8x8 contexts");
		let ended = SIGNIFICANT_8X8
			.iter()
			.zip(&LAST_8X8)
			.zip(&ZIGZAG_8X8)
			.any(|((&sig, &last), &at)| {
				arith.decision(&mut contexts[sig & 15]) && {
					found.push(at);
					arith.decision(&mut contexts[15 + (last & 15)])
				}
			});
		if !ended {
			found.push(63);
		}
		self.levels(&found, TRANSFORM_8X8 + 27, false, coeff)?;
		Ok(())
	}

	/// Reads the levels at the significant positions in reverse scan order (9.3.3.1.3), returning
	/// how many.
	#[inline(always)]
	fn levels<const N: usize>(
		&mut self,
		found: &Positions<N>,
		base: usize,
		chroma_dc: bool,
		coeff: &mut [i32; N],
	) -> Result<u8, Error> {
		let arith = self.arith.active();
		let ctx: &mut [Context; 10] = self.ctx[base..].first_chunk_mut().expect("ten level contexts");
		// The context of a level's first bin, 0 once one was over 1, and of the rest of its bins,
		// which for chroma DC stop one short, before chroma AC's.
		let (mut first, mut rest) = (1usize, 5usize);
		let limit = 9 - usize::from(chroma_dc);
		for &at in found.at[..found.count].iter().rev() {
			let mut abs = 1u32;
			if arith.decision(&mut ctx[first]) {
				abs = 2;
				while abs < 15 && arith.decision(&mut ctx[rest]) {
					abs += 1;
				}
				if abs == 15 {
					abs += arith.exp_golomb(0).ok_or(Error::Range)?;
				}
				first = 0;
				rest = (rest + 1).min(limit);
			} else if first != 0 {
				first = (first + 1).min(4);
			}
			let level = select_unpredictable(arith.bypass(), -(abs as i32), abs as i32);
			if !(-MAX_LEVEL..MAX_LEVEL).contains(&level) {
				return Err(Error::Range);
			}
			coeff[usize::from(at) % N] = level;
		}
		Ok(found.count as u8)
	}
}

/// Where to write the significant coefficients of a block of `N`, a power of two, in scan order.
struct Positions<const N: usize> {
	at: [u8; N],
	count: usize,
}

impl<const N: usize> Positions<N> {
	fn new() -> Self {
		Self { at: [0; N], count: 0 }
	}

	#[inline(always)]
	fn push(&mut self, position: u8) {
		// Each position comes once, so the remainder only spares a bounds check.
		self.at[self.count % N] = position;
		self.count += 1;
	}
}

#[cfg(test)]
mod test;
