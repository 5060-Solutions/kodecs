//! Compare generated SIMD and scalar interpolation with guard pages at both slice boundaries.

use super::each_vectors;
use crate::api::{self, Block, Write};

/// Where the fuzz target places a buffer next to a guard page.
pub trait Memory {
	/// Copies `bytes` to where touching the byte just before them (`at_start`), or just after
	/// them, faults, and returns them there.
	fn place(&mut self, bytes: &[u8], at_start: bool) -> &mut [u8];
}

/// Exact-length vectors, for the tests: a sanitizer, if any, flags accesses outside them.
#[cfg(test)]
pub struct Exact(Vec<u8>);

#[cfg(test)]
impl Memory for Exact {
	fn place(&mut self, bytes: &[u8], _at_start: bool) -> &mut [u8] {
		self.0 = bytes.to_vec();
		&mut self.0
	}
}

/// The first bytes pick a fractional position, size, strides and fill. Repeat
/// the remaining samples to fill exactly the source footprint.
pub fn kernels<M: Memory>(data: &[u8], memory: &mut [M; 2]) {
	let [op, h, src_pad, dst_pad, fill, samples @ ..] = data else {
		return;
	};
	let width = [16, 8, 4][usize::from(op / 16 % 3)];
	let height = usize::from(h % 16) + 1;
	let (x, y) = (op & 3, (op >> 2) & 3);
	let mut samples = samples.iter().copied().cycle().chain(core::iter::repeat(0));
	let [dst_memory, src_memory] = memory;
	let dst_stride = width + usize::from(dst_pad % 32);
	let src_stride = width + 6 + usize::from(src_pad % 32);
	let block = Block {
		dst_stride,
		src_stride,
		at: 0,
		width,
		height,
	};
	let blank = vec![*fill; (height - 1) * dst_stride + width];
	let src: Vec<_> = samples.by_ref().take((height + 5) * src_stride + width + 6).collect();
	for write in [Write::Put, Write::Average] {
		let mut want = blank.clone();
		assert!(api::scalar_luma(&mut want, &src, block, x, y, write));
		each_vectors(|vectors| {
			for start in [false, true] {
				let got = dst_memory.place(&blank, start);
				let input = src_memory.place(&src, start);
				assert!(api::luma(got, input, block, x, y, write));
				assert_eq!(got, want, "{vectors:?}");
			}
		});
	}
}

#[cfg(test)]
mod tests {
	use super::Exact;

	fn run(data: &[u8]) {
		super::kernels(data, &mut [Exact(Vec::new()), Exact(Vec::new())]);
	}

	/// Replays the inputs committed under `fuzz/regressions/kernels/`, and every kernel at every
	/// width and height with the tightest strides.
	#[test]
	fn regressions() {
		for op in 0..48 {
			for h in 0..16 {
				// 17 samples, prime to each tightest stride, so rows and the two operands differ.
				run(&[
					op, h, 0, 0, 0x5a, 1, 200, 3, 255, 0, 77, 128, 9, 250, 31, 64, 17, 222, 5, 140, 99, 0,
				]);
			}
		}
		let dir =
			std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("fuzz/regressions/kernels");
		// The published crate leaves out `fuzz/`. Skip only a missing directory, so an unreadable
		// one fails instead of passing empty.
		if !dir.try_exists().expect("could not check the regression directory") {
			return;
		}
		for entry in std::fs::read_dir(&dir).expect("could not read the regression directory") {
			let path = entry.expect("could not read the regression directory").path();
			run(&std::fs::read(&path).expect("could not read a regression input"));
		}
	}
}
