//! Measures of what coding did to a signal.

use std::f64::consts::PI;

/// `10 log10` of the energy of a signal beside that of its error.
pub fn snr(wanted: &[f32], got: &[f32]) -> f64 {
	assert_eq!(wanted.len(), got.len());
	let (mut signal, mut error) = (1e-30, 1e-30);
	for (&a, &b) in wanted.iter().zip(got) {
		let (a, b) = (f64::from(a), f64::from(b));
		signal += a * a;
		error += (a - b) * (a - b);
	}
	10.0 * (signal / error).log10()
}

const SIZE: usize = 2048;

/// The power spectra of overlapping Hann windows.
struct Spectra {
	window: Vec<f64>,
	turns: Vec<(f64, f64)>,
}

impl Spectra {
	fn new() -> Self {
		let angle = |i: usize| 2.0 * PI * i as f64 / SIZE as f64;
		Self {
			window: (0..SIZE).map(|i| 0.5 - 0.5 * angle(i).cos()).collect(),
			turns: (0..SIZE / 2).map(|i| (angle(i).cos(), -angle(i).sin())).collect(),
		}
	}

	fn power(&self, samples: impl Iterator<Item = f64>) -> Vec<f64> {
		let mut points = vec![(0.0, 0.0); SIZE];
		for (i, sample) in samples.enumerate() {
			points[i.reverse_bits() >> (usize::BITS - SIZE.ilog2())] = (sample * self.window[i], 0.0);
		}
		let mut half = 1;
		while half < SIZE {
			for block in points.chunks_exact_mut(2 * half) {
				let (low, high) = block.split_at_mut(half);
				for (i, (a, b)) in low.iter_mut().zip(high).enumerate() {
					let (cos, sin) = self.turns[i * (SIZE / 2 / half)];
					let turned = (b.0 * cos - b.1 * sin, b.0 * sin + b.1 * cos);
					*b = (a.0 - turned.0, a.1 - turned.1);
					*a = (a.0 + turned.0, a.1 + turned.1);
				}
			}
			half *= 2;
		}
		points[..SIZE / 2].iter().map(|(re, im)| re * re + im * im).collect()
	}
}

/// What [`compare`] finds.
#[derive(Clone, Copy, Debug)]
pub struct Quality {
	pub snr: f64,
	/// The mean distance of the log spectra, over the frames and the lines of the coded band.
	pub lsd: f64,
	/// The mean noise-to-mask ratio in decibels, much as PEAQ (ITU-R BS.1387) has it: the noise in each quarter of a
	/// Bark beside what the signal around it hides.
	pub nmr: f64,
	/// The share of frames with a band whose noise is over the mask by more than 1.5 dB, as in PEAQ's RelDistFrames.
	pub disturbed: f64,
}

/// Compares one channel with what a codec made of it. `hertz` is how far the spectra are compared.
pub fn compare(wanted: &[f32], got: &[f32], rate: u32, hertz: f64) -> Quality {
	assert_eq!(wanted.len(), got.len());
	let spectra = Spectra::new();
	let bark = |hertz: f64| 13.0 * (0.00076 * hertz).atan() + 3.5 * (hertz / 7500.0).powi(2).atan();
	let line = f64::from(rate) / SIZE as f64;
	let last = ((hertz / line) as usize).min(SIZE / 2);
	let band = |i: usize| (4.0 * bark(i as f64 * line)) as usize;
	let bands = band(SIZE / 2) + 1;
	// Below this, nothing is audible: about 90 dB under a sine of full scale.
	let floor = (SIZE as f64 / 4.0).powi(2) * 1e-9;
	let (mut distance, mut ratio, mut disturbed, mut frames) = (0.0, 0.0, 0.0, 0.0);
	for at in (0..(wanted.len() + 1).saturating_sub(SIZE)).step_by(SIZE / 2) {
		let part = |of: &[f32]| of[at..at + SIZE].iter().map(|&it| f64::from(it)).collect::<Vec<_>>();
		let (a, b) = (part(wanted), part(got));
		let signal = spectra.power(a.iter().copied());
		if signal.iter().sum::<f64>() < floor * 100.0 {
			continue;
		}
		let decoded = spectra.power(b.iter().copied());
		let noise = spectra.power(a.iter().zip(&b).map(|(a, b)| a - b));
		let square: f64 = (0..last)
			.map(|i| (10.0 * ((signal[i] + floor) / (decoded[i] + floor)).log10()).powi(2))
			.sum();
		distance += (square / last as f64).sqrt();
		let (mut energy, mut error) = (vec![0.0; bands], vec![0.0; bands]);
		for i in 0..SIZE / 2 {
			energy[band(i)] += signal[i];
			error[band(i)] += noise[i];
		}
		let mut mask: Vec<f64> = energy.iter().map(|it| it * 10f64.powf(-1.2) + floor).collect();
		// 27 dB for each Bark down, and 12 up.
		for i in 1..bands {
			mask[i] = mask[i].max(mask[i - 1] * 10f64.powf(-0.3));
		}
		for i in (1..bands).rev() {
			mask[i - 1] = mask[i - 1].max(mask[i] * 10f64.powf(-0.675));
		}
		let ratios: Vec<f64> = error.iter().zip(&mask).map(|(a, b)| a / b).collect();
		ratio += ratios.iter().sum::<f64>() / bands as f64;
		disturbed += f64::from(u8::from(ratios.iter().any(|&it| it > 1.412)));
		frames += 1.0;
	}
	Quality {
		snr: snr(wanted, got),
		lsd: distance / frames,
		nmr: 10.0 * (ratio / frames).log10(),
		disturbed: disturbed / frames,
	}
}
