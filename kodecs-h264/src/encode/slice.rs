//! A slice's macroblocks written a row at a time, apart from what a row doesn't know before the rows
//! above are written. In CAVLC that is how many macroblocks they left skipped, and where in a byte
//! it starts, and in CABAC the states of its contexts.

use super::cabac::{Neighbour, Overflow, RowBins, States, Writer, zero_words};
use super::{MAX_MB_BITS, cavlc};
use crate::decode::macroblock::{Context, Kind, Mb};
use crate::syntax::Error;
use crate::syntax::write::BitWriter;

/// A row of macroblocks in a slice's entropy coding.
#[derive(Debug)]
pub enum Row {
	Cavlc(RowBits),
	Cabac(Box<RowBins>),
}

impl Row {
	/// A row of CABAC or CAVLC macroblocks.
	pub fn new(cabac: bool) -> Self {
		if cabac {
			Self::Cabac(Box::default())
		} else {
			Self::Cavlc(RowBits::default())
		}
	}

	/// Empties the row. Of a CABAC slice, `states` are about the ones it starts from.
	pub fn clear(&mut self, states: Option<&States>) {
		match self {
			Self::Cavlc(row) => row.clear(),
			Self::Cabac(row) => row.clear(states.expect("a CABAC slice's states").clone()),
		}
	}

	/// Adds the row's next macroblock, between the CABAC syntax of its neighbours `near`. Fails with
	/// `Range`, adding nothing, on one `I_PCM` should code instead.
	pub fn push(&mut self, ctx: &Context, near: [Option<&Neighbour>; 2], mb: &Mb) -> Result<(), Error> {
		match self {
			Self::Cavlc(row) => row.write(ctx, mb),
			Self::Cabac(row) => row.push(ctx.p, near, mb),
		}
	}
}

/// A slice, written from the top.
pub enum Slice {
	Cavlc {
		w: BitWriter,
		/// The macroblocks skipped since the last coded one.
		skipped: u32,
	},
	Cabac(Box<Writer>),
}

impl Slice {
	/// The start of a slice after `header`, of a P slice if `ctx.p`, at `qp`.
	pub fn new(cabac: bool, header: BitWriter, ctx: &Context, qp: i32) -> Self {
		if cabac {
			Self::Cabac(Box::new(Writer::new(header, ctx.p, qp)))
		} else {
			Self::Cavlc { w: header, skipped: 0 }
		}
	}

	/// The states of a CABAC slice's contexts after the rows so far.
	pub fn states(&self) -> Option<States> {
		match self {
			Self::Cavlc { .. } => None,
			Self::Cabac(w) => Some(w.states()),
		}
	}

	/// The bits written so far.
	pub fn bits(&self) -> usize {
		match self {
			Self::Cavlc { w, .. } => w.len(),
			Self::Cabac(w) => w.bits(),
		}
	}

	/// Appends the next `row`, or in CABAC finds a macroblock in it too large.
	pub fn append(&mut self, ctx: &Context, row: &Row) -> Result<Result<(), Overflow>, Error> {
		match (self, row) {
			(Self::Cavlc { w, skipped }, Row::Cavlc(row)) => row.append(ctx, skipped, w).map(Ok),
			(Self::Cabac(w), Row::Cabac(row)) => Ok(w.append(row)),
			_ => unreachable!("a slice's rows share its entropy coding"),
		}
	}

	/// Ends the slice of a picture of `macroblocks`, returning its RBSP.
	pub fn finish(self, macroblocks: usize) -> Result<Vec<u8>, Error> {
		match self {
			Self::Cavlc { mut w, skipped } => {
				if skipped > 0 {
					w.ue(skipped)?;
				}
				Ok(w.trailing())
			}
			Self::Cabac(w) => {
				let (mut rbsp, bins) = w.finish();
				// Its NAL unit is at least a header byte longer, or more with emulation prevention, so this may
				// add a word or two more than it must.
				let words = zero_words(bins, macroblocks as u64, rbsp.len() as u64 + 1);
				rbsp.resize(rbsp.len() + 2 * words as usize, 0);
				Ok(rbsp)
			}
		}
	}
}

/// A row of macroblocks in CAVLC.
#[derive(Debug, Default)]
pub struct RowBits {
	/// The macroblocks skipped before the first coded one, once there is one.
	lead: Option<u32>,
	/// The macroblocks skipped since the last coded one.
	skipped: u32,
	/// Each `I_PCM` macroblock, whose samples align to the slice's bytes, after the bits before it.
	pcm: Vec<(BitWriter, Mb)>,
	/// The bits after the last of them.
	bits: BitWriter,
	/// The macroblock being written, until its bits are known to fit.
	scratch: BitWriter,
}

impl RowBits {
	/// Empties the row.
	pub fn clear(&mut self) {
		self.lead = None;
		self.skipped = 0;
		self.pcm.clear();
		self.bits.clear();
	}

	/// Writes the row's next macroblock, or fails with `Range`, adding nothing, on one that takes more than
	/// [`MAX_MB_BITS`] or has a level CAVLC can't code.
	fn write(&mut self, ctx: &Context, mb: &Mb) -> Result<(), Error> {
		let mut scratch = std::mem::take(&mut self.scratch);
		scratch.clear();
		let result = match mb.kind {
			Kind::Skip | Kind::Pcm => Ok(()),
			_ => cavlc::write(&mut scratch, ctx, mb),
		};
		let result = result.and_then(|()| {
			if scratch.len() > MAX_MB_BITS {
				return Err(Error::Range);
			}
			self.push(ctx, mb, &scratch)
		});
		self.scratch = scratch;
		result
	}

	/// Adds the row's next macroblock, whose `macroblock_layer()` is `bits` unless it is skipped or
	/// `I_PCM`.
	pub fn push(&mut self, ctx: &Context, mb: &Mb, bits: &BitWriter) -> Result<(), Error> {
		if mb.kind == Kind::Skip {
			self.skipped += 1;
			return Ok(());
		}
		let skipped = std::mem::take(&mut self.skipped);
		if self.lead.is_none() {
			self.lead = Some(skipped);
		} else if ctx.p {
			self.bits.ue(skipped)?;
		}
		if mb.kind == Kind::Pcm {
			self.pcm.push((std::mem::take(&mut self.bits), mb.clone()));
		} else {
			self.bits.append(bits);
		}
		Ok(())
	}

	/// Appends the row to the slice in `w`, whose last `skipped` macroblocks are skipped.
	pub fn append(&self, ctx: &Context, skipped: &mut u32, w: &mut BitWriter) -> Result<(), Error> {
		let Some(lead) = self.lead else {
			*skipped += self.skipped;
			return Ok(());
		};
		if ctx.p {
			w.ue(*skipped + lead)?;
		}
		*skipped = self.skipped;
		for (bits, mb) in &self.pcm {
			w.append(bits);
			cavlc::write(w, ctx, mb)?;
		}
		w.append(&self.bits);
		Ok(())
	}
}

#[cfg(test)]
mod test;
