//! Signals to encode. They are the same on every run.

use std::f64::consts::TAU;

struct Noise(u64);

impl Noise {
	/// From -1 to 1.
	fn next(&mut self) -> f64 {
		self.0 = self
			.0
			.wrapping_mul(0x5851_f42d_4c95_7f2d)
			.wrapping_add(0x1405_7b7e_f767_814f);
		f64::from((self.0 >> 32) as u32) / 2f64.powi(31) - 1.0
	}
}

/// Chords of decaying strings, each with eight harmonics, and a little vibrato.
pub fn music(rate: u32, length: usize) -> Vec<f32> {
	let rate = f64::from(rate);
	let mut out = vec![0.0; length];
	let beat = 0.4;
	for (at, chord) in [[220.0, 277.2, 329.6], [196.0, 246.9, 293.7], [174.6, 220.0, 261.6]]
		.iter()
		.cycle()
		.enumerate()
		.take_while(|(at, _)| ((*at as f64 * beat * rate) as usize) < length)
	{
		let start = (at as f64 * beat * rate) as usize;
		for (n, it) in out[start..].iter_mut().enumerate().take((3.0 * beat * rate) as usize) {
			let t = n as f64 / rate;
			for note in chord {
				for h in 1..=8 {
					let hertz = note * f64::from(h);
					if hertz < 0.45 * rate {
						let phase = TAU * (hertz * t + 0.3 * f64::from(h) * (5.0 * t).sin());
						let level = 0.07 / f64::from(h) * (1.0 - (-t * 200.0).exp());
						*it += level * (-t * (2.0 + f64::from(h))).exp() * phase.sin();
					}
				}
			}
		}
	}
	out.into_iter().map(|it| it as f32).collect()
}

/// Vowels, as pulses of a gliding pitch through three resonances, with a hiss after each and then a pause.
pub fn speech(rate: u32, length: usize) -> Vec<f32> {
	const VOWELS: [[f64; 3]; 4] = [
		[730.0, 1090.0, 2440.0],
		[270.0, 2290.0, 3010.0],
		[570.0, 840.0, 2410.0],
		[530.0, 1840.0, 2480.0],
	];
	let rate = f64::from(rate);
	let mut noise = Noise(1);
	let (mut phase, mut last) = (0.0, 0.0);
	let mut memory = [[0.0; 2]; 3];
	let mut out = Vec::with_capacity(length);
	for n in 0..length {
		let t = n as f64 / rate;
		let syllable = t / 0.25;
		let part = syllable.fract();
		phase += (110.0 + 25.0 * (TAU * 0.7 * t).sin()) / rate;
		let mut source = noise.next() * 0.02;
		if phase >= 1.0 {
			phase -= 1.0;
			source += (rate / 8000.0).sqrt() * 2.0;
		}
		let voiced = if part < 0.6 {
			(part * 40.0).min(1.0).min((0.6 - part) * 20.0)
		} else {
			0.0
		};
		let mut sum = 0.0;
		for (hertz, past) in VOWELS[syllable as usize % 4].iter().zip(&mut memory) {
			let radius = (-std::f64::consts::PI * 90.0 / rate).exp();
			let it = source * voiced * (1.0 - radius)
				+ 2.0 * radius * (TAU * hertz.min(0.45 * rate) / rate).cos() * past[0]
				- radius * radius * past[1];
			*past = [it, past[0]];
			sum += it;
		}
		let hiss = noise.next();
		let high = hiss - last;
		last = hiss;
		if (0.62..0.8).contains(&part) {
			sum += 0.02 * high;
		}
		out.push(sum as f32);
	}
	out
}

/// Where the clicks of [`clicks`] start.
pub fn onsets(rate: u32, length: usize) -> impl Iterator<Item = usize> {
	let step = 0.173 * f64::from(rate);
	(1..)
		.map(move |it| (f64::from(it) * step) as usize)
		.take_while(move |it| *it < length)
}

/// Castanets: bursts of rings and noise out of near silence.
pub fn clicks(rate: u32, length: usize) -> Vec<f32> {
	let mut noise = Noise(2);
	let mut out: Vec<f32> = (0..length).map(|_| (noise.next() * 2e-5) as f32).collect();
	for start in onsets(rate, length) {
		for (n, it) in out[start..].iter_mut().enumerate().take(rate as usize / 25) {
			let t = n as f64 / f64::from(rate);
			let ring: f64 = [1150.0, 2310.0, 3370.0]
				.iter()
				.map(|hertz| (TAU * hertz * t).sin())
				.sum();
			*it += ((-t * 220.0).exp() * (0.2 * ring + 0.1 * noise.next())) as f32;
		}
	}
	out
}

/// Two channels with a shared middle and a side of its own.
pub fn stereo(middle: &[f32], side: &[f32]) -> Vec<f32> {
	middle
		.iter()
		.zip(side)
		.flat_map(|(m, s)| [m + 0.3 * s, m - 0.3 * s])
		.collect()
}
