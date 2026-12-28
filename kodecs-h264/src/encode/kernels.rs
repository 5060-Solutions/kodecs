//! The encoder's cost and quantization kernels, each over a [`Strip`]: four 4x4 blocks side by
//! side, as many samples as a vector register holds.
//!
//! [`portable`] is Rust the compiler vectorizes for any target, `avx2` and `neon` the same steps in
//! `core::arch` intrinsics, which take and return values rather than pointers. The tests hold each
//! to scalar twins written from the equations.

use super::transform::QUANT;
use crate::decode::tables::{NORM_CLASS, ZIGZAG};

/// Four rows of 16 samples: four 4x4 blocks side by side.
pub type Strip = [[u8; 16]; 4];

/// The sums of the samples of a 16x16 block's 16 rows, or of its columns.
pub type Sums = [u16; 16];

/// A block's samples in a plane, `stride` apart by row, from its top-left one.
#[derive(Debug, Clone, Copy)]
pub struct Block<'a> {
	pub data: &'a [u8],
	pub stride: usize,
}

impl<'a> Block<'a> {
	/// Row `y`'s first `W` samples.
	#[inline(always)]
	pub fn row<const W: usize>(&self, y: usize) -> &'a [u8; W] {
		self.data[y * self.stride..][..W].try_into().expect("W samples")
	}

	/// The strip of a 16-wide block from row `y`.
	#[inline(always)]
	pub fn strip(&self, y: usize) -> Strip {
		std::array::from_fn(|j| *self.row(y + j))
	}

	/// An 8x8 block's four 4x4 blocks, in raster order.
	pub fn quarters(&self) -> Strip {
		std::array::from_fn(|j| {
			let mut row = [0; 16];
			row[..8].copy_from_slice(self.row::<8>(j));
			row[8..].copy_from_slice(self.row::<8>(4 + j));
			row
		})
	}

	/// The four 4x4 blocks on a 16x16 block's diagonal.
	pub fn diagonal(&self) -> Strip {
		let mut strip = [[0; 16]; 4];
		for (j, row) in strip.iter_mut().enumerate() {
			for (b, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
				out.copy_from_slice(&self.row::<16>(4 * b + j)[4 * b..4 * b + 4]);
			}
		}
		strip
	}

	/// The sums of a 16x16 block's rows, then of its columns.
	pub fn sums(&self) -> (Sums, Sums) {
		let mut columns = [0; 16];
		let rows = std::array::from_fn(|y| {
			let row = self.row::<16>(y);
			for (sum, &sample) in columns.iter_mut().zip(row) {
				*sum += u16::from(sample);
			}
			row.iter().map(|&sample| u16::from(sample)).sum()
		});
		(rows, columns)
	}

	/// How many of a 16x16 block's samples equal the one to their left, of 240.
	pub fn repeats(&self) -> u32 {
		let mut columns = [0u8; 16];
		for y in 0..16 {
			let row = self.row::<16>(y);
			let mut left = [row[0]; 16];
			left[1..].copy_from_slice(&row[..15]);
			for ((sum, a), b) in columns.iter_mut().zip(row).zip(&left) {
				*sum += u8::from(a == b);
			}
		}
		// The first of each row was compared with itself.
		columns.into_iter().map(u32::from).sum::<u32>() - 16
	}

	/// The sum of a 16x16 block's absolute differences from its mean.
	pub fn deviation(&self) -> u32 {
		let mean = (self.sums().0.iter().map(|&s| u32::from(s)).sum::<u32>() / 256) as u8;
		(0..16)
			.map(|y| {
				self.row::<16>(y)
					.iter()
					.map(|&s| u32::from(s.abs_diff(mean)))
					.sum::<u32>()
			})
			.sum()
	}

	/// A 4x4 block, four times.
	pub fn repeated(&self) -> Strip {
		std::array::from_fn(|j| {
			let mut row = [[0; 4]; 4];
			row.fill(*self.row(j));
			*row.as_flattened().first_chunk().expect("16 samples")
		})
	}
}

/// The [`Quant`] rounding of intra blocks.
pub const INTRA: u32 = 3;

/// How a QP quantizes a strip's coefficients.
#[derive(Debug, Clone)]
pub struct Quant {
	/// Each row's multipliers, repeated across its blocks.
	scale: [[u16; 16]; 4],
	/// The right shift after multiplying.
	bits: u32,
	/// What the product is rounded by before the shift.
	round: u32,
	/// The greatest coefficient each multiplier takes to level 0.
	zero: [[u16; 16]; 4],
}

impl Quant {
	/// Quantization at `qp`, of every coefficient or, where the DC is coded apart, of the AC ones,
	/// leaving the DC level 0. A level rounds up over its last `1 / rounding`: a third, [`INTRA`], suits
	/// intra residuals, and less suits ones likelier to be 0.
	pub fn new(qp: i32, dc: bool, rounding: u32) -> Self {
		let quant = &QUANT[(qp % 6) as usize];
		let mut scale: [[u16; 16]; 4] =
			std::array::from_fn(|y| std::array::from_fn(|x| quant[NORM_CLASS[4 * y + x % 4] as usize] as u16));
		if !dc {
			for x in (0..16).step_by(4) {
				scale[0][x] = 0;
			}
		}
		let bits = 15 + (qp / 6) as u32;
		let round = (1 << bits) / rounding;
		let zero = |scale: u16| {
			let most: u32 = (1 << bits) - 1 - round;
			// A coefficient is a signed word.
			most.checked_div(scale.into()).unwrap_or(u32::MAX).min(i16::MAX as u32) as u16
		};
		Self {
			zero: scale.map(|row| row.map(zero)),
			scale,
			bits,
			round,
		}
	}
}

/// A strip's quantized levels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Levels {
	/// The levels, each block's in raster order at its place in the strip.
	pub rows: [[i16; 16]; 4],
	/// Each block's DC coefficient, not quantized.
	pub dc: [i32; 4],
	/// Which blocks have a level other than 0, a bit each.
	pub coded: u8,
}

impl Levels {
	/// Writes block `b`'s levels from scan position `first` on into `out`, returning how many
	/// aren't 0.
	pub fn scan(&self, b: usize, first: usize, out: &mut [i32; 16]) -> u8 {
		*out = [0; 16];
		if self.coded >> b & 1 == 0 {
			return 0;
		}
		let mut count = 0;
		for (out, &at) in out.iter_mut().zip(&ZIGZAG[first..]) {
			let at = usize::from(at);
			*out = self.rows[at / 4][4 * b + at % 4].into();
			count += u8::from(*out != 0);
		}
		count
	}
}

/// The kernels this CPU runs, chosen once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Kernels(Set);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Set {
	Portable,
	/// Only where the CPU has AVX2, which the calls into it rely on.
	#[cfg(target_arch = "x86_64")]
	Avx2,
	#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
	Neon,
}

impl Kernels {
	/// Every set this CPU runs, fastest first.
	fn all() -> impl Iterator<Item = Self> {
		[
			#[cfg(target_arch = "x86_64")]
			std::is_x86_feature_detected!("avx2").then_some(Set::Avx2),
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Some(Set::Neon),
			Some(Set::Portable),
		]
		.into_iter()
		.flatten()
		.map(Self)
	}

	/// The fastest kernels this CPU runs.
	pub fn detect() -> Self {
		Self::all().next().expect("the portable kernels run everywhere")
	}

	/// Each block's SATD: the sum of its absolute Hadamard-transformed differences, halved, a
	/// closer estimate of the bits a residual costs than their plain sum.
	pub fn satd(self, a: &Strip, b: &Strip) -> [u32; 4] {
		match self.0 {
			Set::Portable => portable::satd(a, b),
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::satd(a, b) },
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::satd(a, b) },
		}
	}

	/// The SATD of an 8x8 block.
	pub fn satd8(self, a: Block<'_>, b: Block<'_>) -> u32 {
		match self.0 {
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::satd8(a, b) },
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::satd8(a, b) },
			Set::Portable => portable::satd(&a.quarters(), &b.quarters()).iter().sum(),
		}
	}

	/// The SATD of a 16x16 block, or its upper half's where that is `limit` or more.
	pub fn satd16(self, a: Block<'_>, b: Block<'_>, limit: u32) -> u32 {
		match self.0 {
			Set::Portable => portable::satd16(a, b, limit),
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::satd16(a, b, limit) },
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::satd16(a, b, limit) },
		}
	}

	/// The sum of absolute differences of each 8x8 quadrant of a 16x16 block, a cruder and cheaper
	/// cost than [`satd16`](Self::satd16). The compiler finds NEON's own instruction for it.
	pub fn sads(self, a: Block<'_>, b: Block<'_>) -> [u32; 4] {
		#[cfg(target_arch = "x86_64")]
		if self.0 == Set::Avx2 {
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			return unsafe { avx2::sads(a, b) };
		}
		let (mut upper, mut sums) = ([0; 2], [0u32; 2]);
		// One loop from the first row, whose places the compiler then finds by adding.
		for y in 0..16 {
			if y == 8 {
				upper = sums;
			}
			let (a, b) = (a.row::<16>(y).as_chunks::<8>().0, b.row::<16>(y).as_chunks::<8>().0);
			for (sum, (a, b)) in sums.iter_mut().zip(a.iter().zip(b)) {
				*sum += a.iter().zip(b).map(|(&a, &b)| u32::from(a.abs_diff(b))).sum::<u32>();
			}
		}
		[upper[0], upper[1], sums[0] - upper[0], sums[1] - upper[1]]
	}

	/// The [`Taps`] of a row's half samples `b`, which `row` is from two samples before to three after.
	pub fn across(self, row: &[u8], sums: &mut [Taps]) {
		match self.0 {
			Set::Portable => portable::across(row, sums),
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::across(row, sums) },
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::across(row, sums) },
		}
	}

	/// The half samples right of a row's whole ones, below them, and between four: `b`, `h`, and `j`
	/// (8.4.2.2.1). `rows` are the samples of the row, those of the two above it and the three below, and
	/// `sums` what [`across`](Self::across) gives of each.
	pub fn halves(self, rows: [&[u8]; 6], sums: [&[Taps]; 6], out: [&mut [u8]; 3]) {
		match self.0 {
			Set::Portable => portable::halves(rows, sums, out),
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::halves(rows, sums, out) },
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::halves(rows, sums, out) },
		}
	}

	/// The core transform of `src` less `pred`, quantized.
	pub fn quantize(self, src: &Strip, pred: &Strip, quant: &Quant) -> Levels {
		match self.0 {
			Set::Portable => portable::quantize(src, pred, quant),
			// SAFETY: `all` offers the set only where the CPU has AVX2.
			#[cfg(target_arch = "x86_64")]
			Set::Avx2 => unsafe { avx2::quantize(src, pred, quant) },
			// SAFETY: the target has NEON, by the `cfg`.
			#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
			Set::Neon => unsafe { neon::quantize(src, pred, quant) },
		}
	}
}

/// How many of a row's samples [`Kernels::halves`] works on at once.
const RUN: usize = 32;

/// The unrounded six-tap sums, `b1` (8-4), of a run of samples, in an order of each set's own.
pub type Taps = [i16; RUN];

/// How many runs cover a row of `len` samples, at least one run's.
pub fn runs(len: usize) -> usize {
	len.div_ceil(RUN)
}

/// Where run `n` of a row of `len` samples starts, the last overlapping the one before it.
#[inline(always)]
fn start(n: usize, len: usize) -> usize {
	(RUN * n).min(len - RUN)
}

/// Run `n` of a row of `len` samples.
#[inline(always)]
fn run(row: &[u8], n: usize, len: usize) -> &[u8; RUN] {
	row[start(n, len)..].first_chunk().expect("a run")
}

/// A set's [`Kernels::across`] and [`Kernels::halves`], from its own of a run: `taps` sums six rows of
/// samples, `round` makes samples of sums, and `center` samples of six rows of sums.
///
/// They spell arrays out, as closures that use a feature aren't inlined into `map` and `from_fn`, which
/// don't have it.
macro_rules! halves {
	($(#[$feature:meta])?) => {
		$(#[$feature])?
		pub fn across(row: &[u8], sums: &mut [Taps]) {
			let len = row.len() - 5;
			for (n, sums) in sums.iter_mut().enumerate() {
				let row = &row[start(n, len)..][..RUN + 5];
				*sums = taps([
					run(row, 0, RUN),
					run(&row[1..], 0, RUN),
					run(&row[2..], 0, RUN),
					run(&row[3..], 0, RUN),
					run(&row[4..], 0, RUN),
					run(&row[5..], 0, RUN),
				]);
			}
		}

		$(#[$feature])?
		pub fn halves(rows: [&[u8]; 6], sums: [&[Taps]; 6], [b, h, j]: [&mut [u8]; 3]) {
			let len = b.len();
			let ([r0, r1, r2, r3, r4, r5], [s0, s1, s2, s3, s4, s5]) = (rows, sums);
			for n in 0..runs(len) {
				let to = start(n, len);
				b[to..to + RUN].copy_from_slice(&round(s2[n]));
				let sums = taps([
					run(r0, n, len),
					run(r1, n, len),
					run(r2, n, len),
					run(r3, n, len),
					run(r4, n, len),
					run(r5, n, len),
				]);
				h[to..to + RUN].copy_from_slice(&round(sums));
				j[to..to + RUN].copy_from_slice(&center([&s0[n], &s1[n], &s2[n], &s3[n], &s4[n], &s5[n]]));
			}
		}
	};
}

mod portable {
	use super::{Block, Levels, Quant, RUN, Strip, Taps, run, runs, start};

	halves!();

	#[inline(always)]
	fn taps(rows: [&[u8; RUN]; 6]) -> Taps {
		std::array::from_fn(|x| {
			let [a, b, c, d, e, f] = rows.map(|row| i16::from(row[x]));
			(a + f) - 5 * (b + e) + 20 * (c + d)
		})
	}

	#[inline(always)]
	fn round(sums: Taps) -> [u8; RUN] {
		sums.map(|v| ((v + 16) >> 5).clamp(0, 255) as u8)
	}

	#[inline(always)]
	fn center(rows: [&Taps; 6]) -> [u8; RUN] {
		std::array::from_fn(|x| {
			let [a, b, c, d, e, f] = rows.map(|row| row[x]);
			let (a, b, c) = (a + f, b + e, c + d);
			// (a - 5b + 20c + 512) >> 10, shifting as soon as each term allows: flooring twice floors once.
			// `a`, `b`, and `c` are within -5100..=21420, so only the saturating sum can pass 16 bits, and the
			// sample then clips either way.
			let v = ((((a - b) >> 2) - b).saturating_add(c) >> 2) + c;
			((v + 32) >> 6).clamp(0, 255) as u8
		})
	}

	type Rows = [[i16; 16]; 4];

	#[inline(always)]
	fn difference(a: &Strip, b: &Strip) -> Rows {
		std::array::from_fn(|y| std::array::from_fn(|x| i16::from(a[y][x]) - i16::from(b[y][x])))
	}

	/// Transposes each block.
	#[inline(always)]
	fn transpose(rows: &Rows) -> Rows {
		std::array::from_fn(|y| std::array::from_fn(|x| rows[x % 4][x - x % 4 + y]))
	}

	#[inline(always)]
	fn zip(a: &[i16; 16], b: &[i16; 16], f: impl Fn(i16, i16) -> i16) -> [i16; 16] {
		std::array::from_fn(|x| f(a[x], b[x]))
	}

	#[inline(always)]
	pub fn satd(a: &Strip, b: &Strip) -> [u32; 4] {
		let [a, b, c, d] = &difference(a, b);
		let (s, t) = (zip(a, b, |a, b| a + b), zip(a, b, |a, b| a - b));
		let (u, v) = (zip(c, d, |c, d| c + d), zip(c, d, |c, d| c - d));
		let [a, b, c, d] = &transpose(&[
			zip(&s, &u, |a, b| a + b),
			zip(&s, &u, |a, b| a - b),
			zip(&t, &v, |a, b| a + b),
			zip(&t, &v, |a, b| a - b),
		]);
		// |a + b| + |a - b| is twice the larger of |a| and |b|, which halving takes back.
		let larger = |a: i16, b: i16| a.abs().max(b.abs());
		let sums = zip(
			&zip(&zip(a, b, |a, b| a + b), &zip(c, d, |c, d| c + d), larger),
			&zip(&zip(a, b, |a, b| a - b), &zip(c, d, |c, d| c - d), larger),
			|a, b| a + b,
		);
		std::array::from_fn(|b| (0..4).map(|i| sums[4 * b + i] as u32).sum())
	}

	pub fn satd16(a: Block<'_>, b: Block<'_>, limit: u32) -> u32 {
		let half = |from: usize| -> u32 {
			[from, from + 4]
				.into_iter()
				.flat_map(|y| satd(&a.strip(y), &b.strip(y)))
				.sum()
		};
		let upper = half(0);
		if upper >= limit { upper } else { upper + half(8) }
	}

	/// One dimension of the core transform, down the columns.
	#[inline(always)]
	fn core([x0, x1, x2, x3]: &Rows) -> Rows {
		let (a, b) = (zip(x0, x3, |x, y| x + y), zip(x1, x2, |x, y| x + y));
		let (c, d) = (zip(x1, x2, |x, y| x - y), zip(x0, x3, |x, y| x - y));
		[
			zip(&a, &b, |a, b| a + b),
			zip(&d, &c, |d, c| 2 * d + c),
			zip(&a, &b, |a, b| a - b),
			zip(&d, &c, |d, c| d - 2 * c),
		]
	}

	pub fn quantize(src: &Strip, pred: &Strip, quant: &Quant) -> Levels {
		let w = core(&transpose(&core(&transpose(&difference(src, pred)))));
		let round = quant.round;
		let rows: Rows = std::array::from_fn(|y| {
			std::array::from_fn(|x| {
				let magnitude = u32::from(w[y][x].unsigned_abs()) * u32::from(quant.scale[y][x]) + round;
				let level = (magnitude >> quant.bits) as i16;
				if w[y][x] < 0 { -level } else { level }
			})
		});
		let mut coded = 0;
		for b in 0..4 {
			let any = (0..16).any(|i| {
				let (x, y) = (4 * b + i % 4, i / 4);
				w[y][x].unsigned_abs() > quant.zero[y][x]
			});
			coded |= u8::from(any) << b;
		}
		Levels {
			rows,
			dc: std::array::from_fn(|b| w[0][4 * b].into()),
			coded,
		}
	}
}

/// Every function is safe to call from a CPU with AVX2.
#[cfg(target_arch = "x86_64")]
mod avx2 {
	use core::arch::x86_64::*;
	use core::mem::transmute;

	use super::{Block, Levels, Quant, RUN, Strip, Taps, run, runs, start};

	halves!(#[target_feature(enable = "avx2")]);

	/// The sums of the samples of each lane's lower half, then of each one's upper half.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn taps([a, b, c, d, e, f]: [&[u8; RUN]; 6]) -> Taps {
		let pair = |a: &[u8; RUN], b: &[u8; RUN], weight| {
			// SAFETY: both are 32 bytes, of any bits.
			let (a, b) = unsafe { (transmute::<[u8; RUN], __m256i>(*a), transmute::<[u8; RUN], __m256i>(*b)) };
			let weight = _mm256_set1_epi8(weight);
			(
				_mm256_maddubs_epi16(_mm256_unpacklo_epi8(a, b), weight),
				_mm256_maddubs_epi16(_mm256_unpackhi_epi8(a, b), weight),
			)
		};
		let (a, b, c) = (pair(a, f, 1), pair(b, e, -5), pair(c, d, 20));
		let sum = |a, b, c| _mm256_add_epi16(_mm256_add_epi16(a, b), c);
		// SAFETY: both are 64 bytes, of any bits.
		unsafe { transmute([sum(a.0, b.0, c.0), sum(a.1, b.1, c.1)]) }
	}

	#[inline]
	#[target_feature(enable = "avx2")]
	fn round(sums: Taps) -> [u8; RUN] {
		// SAFETY: both are 64 bytes, of any bits.
		let [lower, upper]: [__m256i; 2] = unsafe { transmute(sums) };
		let shift = |v| _mm256_srai_epi16::<5>(_mm256_add_epi16(v, _mm256_set1_epi16(16)));
		// SAFETY: both are 32 bytes, of any bits.
		unsafe { transmute(_mm256_packus_epi16(shift(lower), shift(upper))) }
	}

	/// The portable kernel's steps.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn center([a, b, c, d, e, f]: [&Taps; 6]) -> [u8; RUN] {
		let pair = |a: &Taps, b: &Taps| {
			// SAFETY: both are 64 bytes, of any bits.
			let (a, b) = unsafe { (transmute::<Taps, [__m256i; 2]>(*a), transmute::<Taps, [__m256i; 2]>(*b)) };
			[_mm256_add_epi16(a[0], b[0]), _mm256_add_epi16(a[1], b[1])]
		};
		let (a, b, c) = (pair(a, f), pair(b, e), pair(c, d));
		let half = |a, b, c| {
			let v = _mm256_sub_epi16(_mm256_srai_epi16::<2>(_mm256_sub_epi16(a, b)), b);
			let v = _mm256_add_epi16(_mm256_srai_epi16::<2>(_mm256_adds_epi16(v, c)), c);
			_mm256_srai_epi16::<6>(_mm256_add_epi16(v, _mm256_set1_epi16(32)))
		};
		// SAFETY: both are 32 bytes, of any bits.
		unsafe { transmute(_mm256_packus_epi16(half(a[0], b[0], c[0]), half(a[1], b[1], c[1]))) }
	}

	#[inline]
	#[target_feature(enable = "avx2")]
	fn load(row: &[u8; 16]) -> __m128i {
		let v = u128::from_le_bytes(*row);
		_mm_set_epi64x((v >> 64) as i64, v as i64)
	}

	#[inline]
	#[target_feature(enable = "avx2")]
	fn difference(a: &Strip, b: &Strip) -> [__m256i; 4] {
		let wide = |row| _mm256_cvtepu8_epi16(load(row));
		[
			_mm256_sub_epi16(wide(&a[0]), wide(&b[0])),
			_mm256_sub_epi16(wide(&a[1]), wide(&b[1])),
			_mm256_sub_epi16(wide(&a[2]), wide(&b[2])),
			_mm256_sub_epi16(wide(&a[3]), wide(&b[3])),
		]
	}

	/// Each block's columns 0 and 1 side by side, then its columns 2 and 3, for the even blocks and
	/// then for the odd ones.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn columns([r0, r1, r2, r3]: [__m256i; 4]) -> [__m256i; 4] {
		let (even01, odd01) = (_mm256_unpacklo_epi16(r0, r1), _mm256_unpackhi_epi16(r0, r1));
		let (even23, odd23) = (_mm256_unpacklo_epi16(r2, r3), _mm256_unpackhi_epi16(r2, r3));
		[
			_mm256_unpacklo_epi32(even01, even23),
			_mm256_unpackhi_epi32(even01, even23),
			_mm256_unpacklo_epi32(odd01, odd23),
			_mm256_unpackhi_epi32(odd01, odd23),
		]
	}

	/// Transposes each block.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn transpose(rows: [__m256i; 4]) -> [__m256i; 4] {
		let [even01, even23, odd01, odd23] = columns(rows);
		[
			_mm256_unpacklo_epi64(even01, odd01),
			_mm256_unpackhi_epi64(even01, odd01),
			_mm256_unpacklo_epi64(even23, odd23),
			_mm256_unpackhi_epi64(even23, odd23),
		]
	}

	/// Each block's SATD, of its `difference`, as four words that sum to it.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn satd_words([a, b, c, d]: [__m256i; 4]) -> __m256i {
		let (s, t) = (_mm256_add_epi16(a, b), _mm256_sub_epi16(a, b));
		let (u, v) = (_mm256_add_epi16(c, d), _mm256_sub_epi16(c, d));
		let [even01, even23, odd01, odd23] = columns([
			_mm256_add_epi16(s, u),
			_mm256_sub_epi16(s, u),
			_mm256_add_epi16(t, v),
			_mm256_sub_epi16(t, v),
		]);
		let sum = |x, y| _mm256_abs_epi16(_mm256_add_epi16(x, y));
		let less = |x, y| _mm256_abs_epi16(_mm256_sub_epi16(x, y));
		// |a + b| + |a - b| is twice the larger of |a| and |b|, which halving takes back.
		let larger = |even, odd| _mm256_max_epi16(_mm256_unpacklo_epi64(even, odd), _mm256_unpackhi_epi64(even, odd));
		_mm256_add_epi16(
			larger(sum(even01, even23), sum(odd01, odd23)),
			larger(less(even01, even23), less(odd01, odd23)),
		)
	}

	#[target_feature(enable = "avx2")]
	pub fn satd(a: &Strip, b: &Strip) -> [u32; 4] {
		let pairs = _mm256_madd_epi16(satd_words(difference(a, b)), _mm256_set1_epi16(1));
		let blocks = _mm256_add_epi32(pairs, _mm256_srli_epi64::<32>(pairs));
		[
			_mm256_extract_epi32::<0>(blocks) as u32,
			_mm256_extract_epi32::<2>(blocks) as u32,
			_mm256_extract_epi32::<4>(blocks) as u32,
			_mm256_extract_epi32::<6>(blocks) as u32,
		]
	}

	/// The sum of the 32-bit lanes.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn total(v: __m256i) -> u32 {
		let v = _mm_add_epi32(_mm256_castsi256_si128(v), _mm256_extracti128_si256::<1>(v));
		let v = _mm_add_epi32(v, _mm_unpackhi_epi64(v, v));
		(_mm_cvtsi128_si32(v) as u32).wrapping_add(_mm_extract_epi32::<1>(v) as u32)
	}

	#[target_feature(enable = "avx2")]
	pub fn satd8(a: Block<'_>, b: Block<'_>) -> u32 {
		// The lower four rows go right of the upper ones, as a strip.
		let row = |block: Block<'_>, y| {
			let [upper, lower] = [y, y + 4].map(|y| i64::from_le_bytes(*block.row::<8>(y)));
			_mm256_cvtepu8_epi16(_mm_set_epi64x(lower, upper))
		};
		let less = |y| _mm256_sub_epi16(row(a, y), row(b, y));
		let words = satd_words([less(0), less(1), less(2), less(3)]);
		total(_mm256_madd_epi16(words, _mm256_set1_epi16(1)))
	}

	#[target_feature(enable = "avx2")]
	pub fn sads(a: Block<'_>, b: Block<'_>) -> [u32; 4] {
		let (mut upper, mut sums) = (_mm_setzero_si128(), _mm_setzero_si128());
		for y in 0..16 {
			if y == 8 {
				upper = sums;
			}
			sums = _mm_add_epi64(sums, _mm_sad_epu8(load(a.row(y)), load(b.row(y))));
		}
		let halves = |sums| [_mm_cvtsi128_si32(sums) as u32, _mm_extract_epi32::<2>(sums) as u32];
		let ([a, b], [c, d]) = (halves(upper), halves(_mm_sub_epi64(sums, upper)));
		[a, b, c, d]
	}

	#[target_feature(enable = "avx2")]
	pub fn satd16(a: Block<'_>, b: Block<'_>, limit: u32) -> u32 {
		let mut sum = _mm256_setzero_si256();
		for y in (0..16).step_by(4) {
			if y == 8 && total(sum) >= limit {
				break;
			}
			let words = satd_words(difference(&a.strip(y), &b.strip(y)));
			sum = _mm256_add_epi32(sum, _mm256_madd_epi16(words, _mm256_set1_epi16(1)));
		}
		total(sum)
	}

	/// One dimension of the core transform, down the columns.
	#[inline]
	#[target_feature(enable = "avx2")]
	fn core([x0, x1, x2, x3]: [__m256i; 4]) -> [__m256i; 4] {
		let (a, b) = (_mm256_add_epi16(x0, x3), _mm256_add_epi16(x1, x2));
		let (c, d) = (_mm256_sub_epi16(x1, x2), _mm256_sub_epi16(x0, x3));
		[
			_mm256_add_epi16(a, b),
			_mm256_add_epi16(_mm256_add_epi16(d, d), c),
			_mm256_sub_epi16(a, b),
			_mm256_sub_epi16(d, _mm256_add_epi16(c, c)),
		]
	}

	#[target_feature(enable = "avx2")]
	pub fn quantize(src: &Strip, pred: &Strip, quant: &Quant) -> Levels {
		let w = core(transpose(core(transpose(difference(src, pred)))));
		let round = _mm256_set1_epi32(quant.round as i32);
		let bits = _mm_cvtsi32_si128(quant.bits as i32);
		let mut levels = Levels {
			rows: [[0; 16]; 4],
			dc: [
				_mm256_extract_epi16::<0>(w[0]) as i16,
				_mm256_extract_epi16::<4>(w[0]) as i16,
				_mm256_extract_epi16::<8>(w[0]) as i16,
				_mm256_extract_epi16::<12>(w[0]) as i16,
			]
			.map(i32::from),
			coded: 0,
		};
		let mut any = _mm256_setzero_si256();
		for (&w, zero) in w.iter().zip(&quant.zero) {
			any = _mm256_or_si256(any, _mm256_cmpgt_epi16(_mm256_abs_epi16(w), words(zero)));
		}
		let zero = _mm256_cmpeq_epi64(any, _mm256_setzero_si256());
		levels.coded = !_mm256_movemask_pd(_mm256_castsi256_pd(zero)) as u8 & 15;
		if levels.coded == 0 {
			return levels;
		}
		for ((w, scale), out) in w.into_iter().zip(&quant.scale).zip(&mut levels.rows) {
			let scale = words(scale);
			let magnitude = _mm256_abs_epi16(w);
			let (lo, hi) = (
				_mm256_mullo_epi16(magnitude, scale),
				_mm256_mulhi_epu16(magnitude, scale),
			);
			let shift = |product| _mm256_srl_epi32(_mm256_add_epi32(product, round), bits);
			let level = _mm256_packs_epi32(
				shift(_mm256_unpacklo_epi16(lo, hi)),
				shift(_mm256_unpackhi_epi16(lo, hi)),
			);
			let level = _mm256_sign_epi16(level, w);
			let quads = [
				_mm256_extract_epi64::<0>(level),
				_mm256_extract_epi64::<1>(level),
				_mm256_extract_epi64::<2>(level),
				_mm256_extract_epi64::<3>(level),
			];
			for (out, quad) in out.as_chunks_mut::<4>().0.iter_mut().zip(quads) {
				*out = std::array::from_fn(|i| (quad >> (16 * i)) as i16);
			}
		}
		levels
	}

	#[inline]
	#[target_feature(enable = "avx2")]
	fn words(v: &[u16; 16]) -> __m256i {
		let quad = |i: usize| (0..4).fold(0u64, |quad, j| quad | u64::from(v[4 * i + j]) << (16 * j)) as i64;
		_mm256_set_epi64x(quad(3), quad(2), quad(1), quad(0))
	}
}

/// Every function is safe to call from a target with NEON. A register holds half a strip's row.
#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
mod neon {
	use core::arch::aarch64::*;
	use core::mem::transmute;

	use super::{Block, Levels, Quant, RUN, Strip, Taps, run, runs, start};

	halves!(#[target_feature(enable = "neon")]);

	#[inline]
	#[target_feature(enable = "neon")]
	fn taps([a, b, c, d, e, f]: [&[u8; RUN]; 6]) -> Taps {
		let pair = |a: &[u8; RUN], b: &[u8; RUN]| {
			type Run = [uint8x16_t; 2];
			// SAFETY: both are 32 bytes, of any bits.
			let (a, b) = unsafe { (transmute::<[u8; RUN], Run>(*a), transmute::<[u8; RUN], Run>(*b)) };
			let lower = |a, b| vaddl_u8(vget_low_u8(a), vget_low_u8(b));
			[
				lower(a[0], b[0]),
				vaddl_high_u8(a[0], b[0]),
				lower(a[1], b[1]),
				vaddl_high_u8(a[1], b[1]),
			]
		};
		let (a, b, c) = (pair(a, f), pair(b, e), pair(c, d));
		let sum = |i: usize| vmlsq_n_u16(vmlaq_n_u16(a[i], c[i], 20), b[i], 5);
		// SAFETY: both are 64 bytes, of any bits.
		unsafe { transmute([sum(0), sum(1), sum(2), sum(3)]) }
	}

	#[inline]
	#[target_feature(enable = "neon")]
	fn round(sums: Taps) -> [u8; RUN] {
		// SAFETY: both are 64 bytes, of any bits.
		let sums: [[int16x8_t; 2]; 2] = unsafe { transmute(sums) };
		let half = |[lower, upper]: [int16x8_t; 2]| vqrshrun_high_n_s16::<5>(vqrshrun_n_s16::<5>(lower), upper);
		// SAFETY: both are 32 bytes, of any bits.
		unsafe { transmute([half(sums[0]), half(sums[1])]) }
	}

	/// The portable kernel's steps.
	#[inline]
	#[target_feature(enable = "neon")]
	fn center([a, b, c, d, e, f]: [&Taps; 6]) -> [u8; RUN] {
		let pair = |a: &Taps, b: &Taps| {
			type Run = [int16x8_t; 4];
			// SAFETY: both are 64 bytes, of any bits.
			let (a, b) = unsafe { (transmute::<Taps, Run>(*a), transmute::<Taps, Run>(*b)) };
			[
				vaddq_s16(a[0], b[0]),
				vaddq_s16(a[1], b[1]),
				vaddq_s16(a[2], b[2]),
				vaddq_s16(a[3], b[3]),
			]
		};
		let (a, b, c) = (pair(a, f), pair(b, e), pair(c, d));
		let sum = |i: usize| {
			let v = vsubq_s16(vshrq_n_s16::<2>(vsubq_s16(a[i], b[i])), b[i]);
			vsraq_n_s16::<2>(c[i], vqaddq_s16(v, c[i]))
		};
		let half = |i: usize| vqrshrun_high_n_s16::<6>(vqrshrun_n_s16::<6>(sum(i)), sum(i + 1));
		// SAFETY: both are 32 bytes, of any bits.
		unsafe { transmute([half(0), half(2)]) }
	}

	#[inline]
	#[target_feature(enable = "neon")]
	fn subtract(a: [u8; 8], b: [u8; 8]) -> int16x8_t {
		let load = |row| vcreate_u8(u64::from_le_bytes(row));
		vreinterpretq_s16_u16(vsubl_u8(load(a), load(b)))
	}

	/// The left or right half of a strip, two blocks, widened to words, `a` less `b`.
	#[inline]
	#[target_feature(enable = "neon")]
	fn difference(a: &Strip, b: &Strip, half: usize) -> [int16x8_t; 4] {
		let row = |y: usize| {
			let [a, b] = [a, b].map(|strip| *strip[y][8 * half..].first_chunk().expect("8 samples"));
			subtract(a, b)
		};
		[row(0), row(1), row(2), row(3)]
	}

	/// Transposes each block.
	#[inline]
	#[target_feature(enable = "neon")]
	fn transpose([r0, r1, r2, r3]: [int16x8_t; 4]) -> [int16x8_t; 4] {
		let wide = |v| vreinterpretq_s32_s16(v);
		let (top, bottom) = (vtrnq_s16(r0, r1), vtrnq_s16(r2, r3));
		let even = vtrnq_s32(wide(top.0), wide(bottom.0));
		let odd = vtrnq_s32(wide(top.1), wide(bottom.1));
		[even.0, odd.0, even.1, odd.1].map(|v| vreinterpretq_s16_s32(v))
	}

	/// Two blocks' SATD.
	#[inline]
	#[target_feature(enable = "neon")]
	fn satd_half(a: &Strip, b: &Strip, half: usize) -> uint32x2_t {
		satd_pair(difference(a, b, half))
	}

	#[target_feature(enable = "neon")]
	pub fn satd8(a: Block<'_>, b: Block<'_>) -> u32 {
		let row = |y| subtract(*a.row(y), *b.row(y));
		let top = satd_pair([row(0), row(1), row(2), row(3)]);
		vaddv_u32(vadd_u32(top, satd_pair([row(4), row(5), row(6), row(7)])))
	}

	/// The SATD of two blocks of differences side by side.
	#[inline]
	#[target_feature(enable = "neon")]
	fn satd_pair([a, b, c, d]: [int16x8_t; 4]) -> uint32x2_t {
		let (s, t) = (vaddq_s16(a, b), vsubq_s16(a, b));
		let (u, v) = (vaddq_s16(c, d), vsubq_s16(c, d));
		let [a, b, c, d] = transpose([vaddq_s16(s, u), vsubq_s16(s, u), vaddq_s16(t, v), vsubq_s16(t, v)]);
		// |a + b| + |a - b| is twice the larger of |a| and |b|, which halving takes back.
		let larger = |a, b| vmaxq_s16(vabsq_s16(a), vabsq_s16(b));
		let sums = vaddq_s16(
			larger(vaddq_s16(a, b), vaddq_s16(c, d)),
			larger(vsubq_s16(a, b), vsubq_s16(c, d)),
		);
		let pairs = vpaddlq_s16(sums);
		vreinterpret_u32_s32(vpadd_s32(vget_low_s32(pairs), vget_high_s32(pairs)))
	}

	#[target_feature(enable = "neon")]
	pub fn satd(a: &Strip, b: &Strip) -> [u32; 4] {
		let (left, right) = (satd_half(a, b, 0), satd_half(a, b, 1));
		[
			vget_lane_u32::<0>(left),
			vget_lane_u32::<1>(left),
			vget_lane_u32::<0>(right),
			vget_lane_u32::<1>(right),
		]
	}

	#[target_feature(enable = "neon")]
	pub fn satd16(a: Block<'_>, b: Block<'_>, limit: u32) -> u32 {
		let mut sum = vdup_n_u32(0);
		for y in (0..16).step_by(4) {
			if y == 8 && vaddv_u32(sum) >= limit {
				break;
			}
			let (a, b) = (a.strip(y), b.strip(y));
			sum = vadd_u32(sum, vadd_u32(satd_half(&a, &b, 0), satd_half(&a, &b, 1)));
		}
		vaddv_u32(sum)
	}

	/// One dimension of the core transform, down the columns.
	#[inline]
	#[target_feature(enable = "neon")]
	fn core([x0, x1, x2, x3]: [int16x8_t; 4]) -> [int16x8_t; 4] {
		let (a, b) = (vaddq_s16(x0, x3), vaddq_s16(x1, x2));
		let (c, d) = (vsubq_s16(x1, x2), vsubq_s16(x0, x3));
		[
			vaddq_s16(a, b),
			vaddq_s16(vaddq_s16(d, d), c),
			vsubq_s16(a, b),
			vsubq_s16(d, vaddq_s16(c, c)),
		]
	}

	#[target_feature(enable = "neon")]
	pub fn quantize(src: &Strip, pred: &Strip, quant: &Quant) -> Levels {
		let round = vdupq_n_u32(quant.round);
		// A negative left shift is a right one.
		let bits = vdupq_n_s32(-(quant.bits as i32));
		let mut levels = Levels {
			rows: [[0; 16]; 4],
			dc: [0; 4],
			coded: 0,
		};
		for half in 0..2 {
			let w = core(transpose(core(transpose(difference(src, pred, half)))));
			levels.dc[2 * half] = vgetq_lane_s16::<0>(w[0]).into();
			levels.dc[2 * half + 1] = vgetq_lane_s16::<4>(w[0]).into();
			// Both halves' multipliers are the same.
			let quad = |row: &[u16; 16]| {
				let word = |i: usize| u64::from(row[i]) | u64::from(row[i + 1]) << 16;
				vcreate_u16(word(0) | word(2) << 32)
			};
			let mut any = vdupq_n_u16(0);
			for (w, zero) in w.into_iter().zip(&quant.zero) {
				let zero = quad(zero);
				any = vorrq_u16(
					any,
					vcgtq_u16(vreinterpretq_u16_s16(vabsq_s16(w)), vcombine_u16(zero, zero)),
				);
			}
			let any = vreinterpretq_u64_u16(any);
			let coded = u8::from(vgetq_lane_u64::<0>(any) != 0) | u8::from(vgetq_lane_u64::<1>(any) != 0) << 1;
			levels.coded |= coded << (2 * half);
			if coded == 0 {
				continue;
			}
			for ((w, scale), out) in w.into_iter().zip(&quant.scale).zip(&mut levels.rows) {
				let scale = quad(scale);
				let magnitude = vreinterpretq_u16_s16(vabsq_s16(w));
				let shift = |product| vmovn_u32(vshlq_u32(vaddq_u32(product, round), bits));
				let level = vreinterpretq_s16_u16(vcombine_u16(
					shift(vmull_u16(vget_low_u16(magnitude), scale)),
					shift(vmull_u16(vget_high_u16(magnitude), scale)),
				));
				let level = vreinterpretq_u64_s16(vbslq_s16(vcltzq_s16(w), vnegq_s16(level), level));
				let quads = [vgetq_lane_u64::<0>(level), vgetq_lane_u64::<1>(level)];
				for (b, quad) in quads.into_iter().enumerate() {
					let at = 8 * half + 4 * b;
					let row: [i16; 4] = std::array::from_fn(|i| (quad >> (16 * i)) as i16);
					out[at..at + 4].copy_from_slice(&row);
				}
			}
		}
		levels
	}
}

#[cfg(test)]
mod test;
