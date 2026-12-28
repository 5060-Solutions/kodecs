//! The filterbank of ISO/IEC 14496-3 as the standard writes it, in `f64`, which the tests compare with.
#![forbid(unsafe_code)]
pub mod he;

pub mod fixtures;
pub mod loas;
pub mod quality;

use kodecs_aac::internals::{Sequence, Shape};
use std::f64::consts::PI;

fn bessel(x: f64) -> f64 {
	let (mut sum, mut term) = (1.0, 1.0);
	for k in 1..60 {
		term *= (x / 2.0 / f64::from(k)).powi(2);
		sum += term;
	}
	sum
}

/// The rising half of a window (4.6.11.3.2).
fn window(shape: Shape, half: usize) -> Vec<f64> {
	match shape {
		Shape::Sine => (0..half)
			.map(|n| (PI / (2 * half) as f64 * (n as f64 + 0.5)).sin())
			.collect(),
		Shape::Kaiser => {
			let alpha = if half == 1024 { 4.0 } else { 6.0 };
			let weights: Vec<f64> = (0..=half)
				.map(|p| bessel(PI * alpha * (1.0 - (2.0 * p as f64 / half as f64 - 1.0).powi(2)).sqrt()))
				.collect();
			let total: f64 = weights.iter().sum();
			let mut sum = 0.0;
			weights[..half]
				.iter()
				.map(|it| {
					sum += it;
					(sum / total).sqrt()
				})
				.collect()
		}
	}
}

pub const SEQUENCES: [Sequence; 4] = [
	Sequence::OnlyLong,
	Sequence::LongStart,
	Sequence::EightShort,
	Sequence::LongStop,
];

/// The windows of a frame, each with where it starts.
pub fn windows(sequence: Sequence, before: Shape, shape: Shape) -> Vec<(usize, Vec<f64>)> {
	let falling = |shape, half| window(shape, half).into_iter().rev();
	match sequence {
		Sequence::EightShort => (0..8)
			.map(|it| {
				let first = if it == 0 { before } else { shape };
				(
					448 + 128 * it,
					window(first, 128).into_iter().chain(falling(shape, 128)).collect(),
				)
			})
			.collect(),
		_ => {
			let mut whole: Vec<f64> = Vec::new();
			if let Sequence::LongStop = sequence {
				whole.extend([0.0; 448]);
				whole.extend(window(before, 128));
				whole.extend([1.0; 448]);
			} else {
				whole.extend(window(before, 1024));
			}
			if let Sequence::LongStart = sequence {
				whole.extend([1.0; 448]);
				whole.extend(falling(shape, 128));
				whole.extend([0.0; 448]);
			} else {
				whole.extend(falling(shape, 1024));
			}
			vec![(0, whole)]
		}
	}
}

/// `cos(2π/N (n + n0)(k + ½))`, whose angle is a multiple of `2π / 4N`.
pub struct Cosines(Vec<f64>);

impl Cosines {
	pub fn new(size: usize) -> Cosines {
		Cosines(
			(0..4 * size)
				.map(|it| (2.0 * PI * it as f64 / (4 * size) as f64).cos())
				.collect(),
		)
	}

	pub fn at(&self, n: usize, k: usize) -> f64 {
		let size = self.0.len() / 4;
		self.0[(2 * n + size / 2 + 1) * (2 * k + 1) % (4 * size)]
	}
}

/// Independent IMDCT, windowing and overlap-add on one channel.
pub fn synthesis(
	spectrum: &[f32],
	windows: &[(usize, Vec<f64>)],
	cosines: &Cosines,
	overlap: &mut Vec<f64>,
) -> Vec<f64> {
	let mut exact = std::mem::take(overlap);
	exact.resize(2048, 0.0);
	for (index, (start, window)) in windows.iter().enumerate() {
		let count = window.len() / 2;
		let lines = &spectrum[count * index..][..count];
		for (n, weight) in window.iter().enumerate() {
			let sum: f64 = lines
				.iter()
				.enumerate()
				.map(|(k, it)| f64::from(*it) * cosines.at(n, k))
				.sum();
			exact[start + n] += weight * sum / count as f64;
		}
	}
	*overlap = exact.split_off(1024);
	exact
}
