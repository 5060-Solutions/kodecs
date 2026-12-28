//! Reference planes and the safe boundary to Rattle motion compensation (8.4.2.2).
#![forbid(unsafe_code)]

#[cfg(any(test, fuzzing))]
pub mod fuzz;
#[cfg(not(verus_keep_ghost))]
mod interpolate;
#[cfg(not(verus_keep_ghost))]
pub use interpolate::*;
#[cfg(test)]
mod tests;
#[cfg(all(not(verus_keep_ghost), any(test, fuzzing, feature = "internals")))]
mod vectors;
#[cfg(all(not(verus_keep_ghost), any(test, fuzzing, feature = "internals")))]
pub use vectors::*;

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Samples of padding around a [`Plane`], replicating its edges: blocks whose filter footprint
/// stays inside it read the plane directly, and the rest go through edge emulation.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub const PAD: usize = 32;

/// The widest picture any level allows, in samples: 16 * 1055 (see `Sps::lemma_dpb_bounded`).
#[cfg(verus_keep_ghost)]
#[verus_verify]
pub const MAX_DIM: usize = 16880;

/// A reference picture's plane, padded by [`PAD`] samples of its replicated edges.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Debug, Clone)]
pub struct Plane {
	/// The samples, `stride` per row, `height + 2 * PAD` rows.
	pub data: Vec<u8>,
	/// The picture's width in samples.
	pub width: usize,
	/// The picture's height in samples.
	pub height: usize,
	/// `width + 2 * PAD`.
	pub stride: usize,
}

#[cfg(verus_keep_ghost)]
verus! {

impl Plane {
	/// The layout every [`Plane`] keeps.
	pub open spec fn wf(&self) -> bool {
		&&& 1 <= self.width <= MAX_DIM
		&&& 1 <= self.height <= MAX_DIM
		&&& self.stride == self.width + 2 * PAD
		&&& self.data.len() == self.stride * (self.height + 2 * PAD)
	}
}

} // verus!

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl Plane {
	/// A zeroed `width` by `height` plane.
	// Trusted: `vec!` sizes it exactly, which Verus's model of `vec!` cannot see.
	#[cfg_attr(verus_keep_ghost, verifier::external_body)]
	#[cfg_attr(verus_keep_ghost, verus_spec(p =>
		requires
			1 <= width <= MAX_DIM,
			1 <= height <= MAX_DIM,
		ensures
			p.wf(),
	))]
	pub fn new(width: usize, height: usize) -> Plane {
		let stride = width + 2 * PAD;
		let rows = height + 2 * PAD;
		Plane {
			data: vec![0; stride * rows],
			width,
			height,
			stride,
		}
	}

	/// Fills the padding by replicating the picture's edge samples, as a reference picture's
	/// out-of-picture samples read (8-228, 8-229).
	#[cfg_attr(verus_keep_ghost, verus_spec(
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			final(self).width == old(self).width,
			final(self).height == old(self).height,
	))]
	pub fn extend(&mut self) {
		let stride = self.stride;
		let mut row: usize = PAD;
		// Each picture row's side padding, from its first and last samples.
		#[cfg_attr(verus_keep_ghost, verus_spec(
			invariant
				self.wf(),
				self.width == old(self).width,
				self.height == old(self).height,
				stride == self.stride,
				PAD <= row <= PAD + self.height,
			decreases PAD + self.height - row,
		))]
		while row < PAD + self.height {
			proof! {
				assert((row + 1) * stride <= self.data.len()) by (nonlinear_arith)
					requires
						row < self.height + 2 * PAD,
						self.data.len() == stride * (self.height + 2 * PAD),
				;
				assert((row + 1) * stride == row * stride + stride) by (nonlinear_arith);
			}
			let at = row * stride;
			let left = self.data[at + PAD];
			let right = self.data[at + PAD + self.width - 1];
			fill(&mut self.data, at, PAD, left);
			fill(&mut self.data, at + PAD + self.width, PAD, right);
			row += 1;
		}
		// The rows above and below repeat the first and last padded rows whole.
		proof! {
			assert((PAD + self.height - 1) * stride <= self.data.len()) by (nonlinear_arith)
				requires
					self.height >= 1,
					self.data.len() == stride * (self.height + 2 * PAD),
			;
		}
		let first = PAD * stride;
		let last = (PAD + self.height - 1) * stride;
		let mut k: usize = 0;
		#[cfg_attr(verus_keep_ghost, verus_spec(
			invariant
				self.wf(),
				self.width == old(self).width,
				self.height == old(self).height,
				stride == self.stride,
				first == PAD * stride,
				last == (PAD + self.height - 1) * stride,
				k <= PAD,
			decreases PAD - k,
		))]
		while k < PAD {
			proof! {
				assert((PAD + self.height + k + 1) * stride <= self.data.len()) by (nonlinear_arith)
					requires
						k < PAD,
						self.data.len() == stride * (self.height + 2 * PAD),
				;
				assert((PAD + self.height + k) * stride + stride == (PAD + self.height + k + 1) * stride)
					by (nonlinear_arith);
				assert(k * stride + stride <= first) by (nonlinear_arith)
					requires
						k < PAD,
						first == PAD * stride,
				;
				assert(last + stride <= self.data.len()) by (nonlinear_arith)
					requires
						self.height >= 1,
						last == (PAD + self.height - 1) * stride,
						self.data.len() == stride * (self.height + 2 * PAD),
				;
				assert(first + stride <= self.data.len()) by (nonlinear_arith)
					requires
						self.height >= 1,
						first == PAD * stride,
						self.data.len() == stride * (self.height + 2 * PAD),
				;
			}
			copy_row(&mut self.data, first, k * stride, stride);
			copy_row(&mut self.data, last, (PAD + self.height + k) * stride, stride);
			k += 1;
		}
	}
}

/// Sets `len` bytes from `at` to `v`.
// Trusted: a safe slice fill, opaque to Verus, which can't change the vector's length.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verifier::external_body)]
#[cfg_attr(verus_keep_ghost, verus_spec(
	requires
		at + len <= old(data).len(),
	ensures
		final(data).len() == old(data).len(),
))]
#[expect(clippy::ptr_arg, reason = "Verus states the vector's length, not a slice's")]
fn fill(data: &mut Vec<u8>, at: usize, len: usize, v: u8) {
	data[at..at + len].fill(v);
}

/// Copies `len` bytes from `from` to `to`.
// Trusted: a safe `copy_within`, opaque to Verus, which can't change the vector's length.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[cfg_attr(verus_keep_ghost, verifier::external_body)]
#[cfg_attr(verus_keep_ghost, verus_spec(
	requires
		from + len <= old(data).len(),
		to + len <= old(data).len(),
	ensures
		final(data).len() == old(data).len(),
))]
#[expect(clippy::ptr_arg, reason = "Verus states the vector's length, not a slice's")]
fn copy_row(data: &mut Vec<u8>, from: usize, to: usize, len: usize) {
	data.copy_within(from..from + len, to);
}
