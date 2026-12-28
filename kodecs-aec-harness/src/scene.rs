//! Deterministic synthetic calls: talkers, rooms and loudspeakers, and what is left of them in the output.
//! All of it is made up here, so the tests need no recordings.

use kodecs_aec::{AudioProcessor, FrameRate, Stream, Telemetry};
use std::f64::consts::TAU;

/// What came out of a call.
pub struct Call {
	/// Each capture channel's output.
	pub output: Vec<Vec<f32>>,
	/// The telemetry of each capture frame.
	pub telemetry: Vec<Telemetry>,
}

/// Cancel the echo of `render` in `capture`, one plane for each channel, both at this rate. Before each
/// capture frame come as many render frames as `paced` says, for as long as there are any.
pub fn call(rate: FrameRate, render: &[&[f32]], capture: &[&[f32]], paced: impl Fn(usize) -> usize) -> Call {
	let n = rate.frame_samples();
	let mut dsp = AudioProcessor::new(Stream::new(rate, render.len()), Stream::new(rate, capture.len())).unwrap();
	let mut output = vec![Vec::with_capacity(capture[0].len()); capture.len()];
	let mut telemetry = Vec::new();
	let mut played = 0;
	for i in 0..capture[0].len() / n {
		for _ in 0..paced(i) {
			if (played + 1) * n > render[0].len() {
				break;
			}
			let frames: Vec<&[f32]> = render.iter().map(|plane| &plane[played * n..][..n]).collect();
			let mut bands = vec![vec![0.0; n]; render.len()];
			let mut dest: Vec<&mut [f32]> = bands.iter_mut().map(Vec::as_mut_slice).collect();
			dsp.process_render(&frames, &mut dest).unwrap();
			played += 1;
		}
		let mut frames: Vec<Vec<f32>> = capture.iter().map(|plane| plane[i * n..][..n].to_vec()).collect();
		let mut planes: Vec<&mut [f32]> = frames.iter_mut().map(Vec::as_mut_slice).collect();
		telemetry.push(dsp.process_capture(&mut planes).unwrap());
		for (out, frame) in output.iter_mut().zip(&frames) {
			out.extend_from_slice(frame);
		}
	}
	Call { output, telemetry }
}

/// The linear congruential generator `ranqd1` from Numerical Recipes, mixed by its high half.
#[derive(Clone)]
pub struct Random(u64);

impl Random {
	/// A sequence of its own for each seed.
	pub const fn new(seed: u64) -> Self {
		Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x1234_5678_9abc_def1)
	}

	/// Uniform from 0 to 1.
	pub fn unit(&mut self) -> f64 {
		self.0 = self
			.0
			.wrapping_mul(0x5851_f42d_4c95_7f2d)
			.wrapping_add(0x1405_7b7e_f767_814f);
		(self.0 >> 32) as f64 / 4_294_967_296.0
	}

	/// Uniform from -1 to 1.
	pub fn signed(&mut self) -> f64 {
		2.0 * self.unit() - 1.0
	}

	/// Normal, with a variance of one.
	pub fn normal(&mut self) -> f64 {
		(-2.0 * (1.0 - self.unit()).ln()).sqrt() * (TAU * self.unit()).cos()
	}
}

/// Steady noise with this RMS.
pub fn noise(seed: u64, len: usize, rms: f64) -> Vec<f32> {
	let mut random = Random::new(seed);
	(0..len).map(|_| (rms * random.normal()) as f32).collect()
}

/// A talker: syllables of a glottal pulse train or of a hiss through three moving formants, with pauses
/// between words. The RMS is that of the whole signal.
pub fn speech(seed: u64, rate: usize, len: usize, rms: f64) -> Vec<f32> {
	let fs = rate as f64;
	let mut random = Random::new(seed);
	let pitch = 90.0 + 120.0 * random.unit();
	let mut out = vec![0.0_f64; len];
	let mut at = 0;
	let mut phase = 0.0;
	while at < len {
		let voiced = random.unit() < 0.75;
		let syllable = ((0.09 + 0.16 * random.unit()) * fs) as usize;
		let formants = [
			(300.0 + 500.0 * random.unit(), 80.0),
			(900.0 + 1300.0 * random.unit(), 110.0),
			(2300.0 + 900.0 * random.unit(), 180.0),
			(3500.0 + 3000.0 * random.unit(), 500.0),
		];
		let f0 = pitch * (0.85 + 0.3 * random.unit());
		let level = 0.4 + 0.6 * random.unit();
		let mut state = [[0.0_f64; 2]; 4];
		for i in 0..syllable {
			let t = i as f64 / syllable as f64;
			let source = if voiced {
				phase += f0 * (1.0 + 0.1 * (TAU * t).sin()) / fs;
				let pulse = if phase >= 1.0 { 1.0 } else { 0.0 };
				phase = phase.fract();
				pulse + 0.01 * random.signed()
			} else {
				0.08 * random.signed()
			};
			// Parallel resonators. A hiss is mostly in the upper ones.
			let mut sum = 0.0;
			for (k, ((frequency, width), z)) in formants.iter().zip(&mut state).enumerate() {
				if frequency * 2.2 > fs {
					continue;
				}
				let r = (-std::f64::consts::PI * width / fs).exp();
				let w = TAU * frequency / fs;
				let y = source * (1.0 - r) + 2.0 * r * w.cos() * z[0] - r * r * z[1];
				*z = [y, z[0]];
				let part = if voiced {
					[1.0, 0.6, 0.35, 0.25][k]
				} else {
					[0.05, 0.2, 0.7, 1.5][k]
				};
				sum += part * y;
			}
			if let Some(sample) = out.get_mut(at + i) {
				*sample = level * sum * (std::f64::consts::PI * t).sin().powf(0.7);
			}
		}
		at += syllable;
		if random.unit() < 0.25 {
			at += ((0.05 + 0.35 * random.unit()) * fs) as usize;
		}
	}
	let power = out.iter().map(|x| x * x).sum::<f64>() / len as f64;
	let scale = rms / power.sqrt();
	out.iter().map(|x| (x * scale) as f32).collect()
}

/// A room from its source to a microphone: a direct sound after `delay` samples, then reflections that lose
/// 60 dB over `rt60` seconds. The gain is that of the direct sound.
pub fn room(seed: u64, rate: usize, delay: usize, rt60: f64, gain: f64) -> Vec<f32> {
	let mut random = Random::new(seed);
	let len = delay + 1 + (rt60 * rate as f64) as usize;
	let decay = 1000.0_f64.ln() / (rt60 * rate as f64);
	// The room is denser at a higher rate, with the same energy.
	let density = (16000.0 / rate as f64).sqrt();
	(0..len)
		.map(|i| {
			let x = match i.checked_sub(delay) {
				None => 0.0,
				Some(0) => 1.0,
				Some(t) => 0.12 * density * random.normal() * (-decay * t as f64).exp(),
			};
			(gain * x) as f32
		})
		.collect()
}

/// What a room makes of a signal.
pub fn convolve(signal: &[f32], room: &[f32]) -> Vec<f32> {
	let mut out = vec![0.0_f32; signal.len()];
	for (lag, &h) in room.iter().enumerate().filter(|(_, h)| **h != 0.0) {
		for (y, &x) in out.iter_mut().skip(lag).zip(signal) {
			*y += h * x;
		}
	}
	out
}

/// A loudspeaker or amplifier that saturates at `limit`.
pub fn saturate(signal: &[f32], limit: f32) -> Vec<f32> {
	signal.iter().map(|x| limit * (x / limit).tanh()).collect()
}

/// Play a signal by a clock that is `ppm` millionths faster, by a windowed sinc between samples.
pub fn skew(signal: &[f32], ppm: f64) -> Vec<f32> {
	(0..signal.len())
		.map(|i| {
			let position = i as f64 * (1.0 + ppm * 1e-6);
			let base = position.floor();
			let part = position - base;
			let mut sum = 0.0;
			for k in -15..=16_i64 {
				let Some(&x) = usize::try_from(base as i64 + k).ok().and_then(|at| signal.get(at)) else {
					continue;
				};
				let t = part - k as f64;
				let sinc = if t.abs() < 1e-9 {
					1.0
				} else {
					(TAU / 2.0 * t).sin() / (TAU / 2.0 * t)
				};
				sum += f64::from(x) * sinc * (0.5 + 0.5 * (TAU / 2.0 * t / 16.5).cos());
			}
			sum as f32
		})
		.collect()
}

/// Add signals of one length.
pub fn mix(parts: &[&[f32]]) -> Vec<f32> {
	(0..parts[0].len())
		.map(|i| parts.iter().map(|part| part[i]).sum())
		.collect()
}

/// Mean power.
pub fn power(signal: &[f32]) -> f64 {
	signal.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / signal.len().max(1) as f64
}

/// A ratio of two powers in decibels.
pub fn decibels(above: f64, below: f64) -> f64 {
	10.0 * ((above + 1e-15) / (below + 1e-15)).log10()
}

/// How much louder the clean signal is than what differs from it in the output, in decibels, after the gain
/// that fits best.
pub fn fidelity(clean: &[f32], output: &[f32]) -> f64 {
	let cross: f64 = clean
		.iter()
		.zip(output)
		.map(|(a, b)| f64::from(*a) * f64::from(*b))
		.sum();
	let own: f64 = clean.iter().map(|a| f64::from(*a).powi(2)).sum();
	let gain = cross / own;
	let error = clean
		.iter()
		.zip(output)
		.map(|(a, b)| (f64::from(*b) - gain * f64::from(*a)).powi(2))
		.sum::<f64>();
	decibels(gain * gain * own, error)
}

/// The root mean square difference of the two log spectra in decibels, over the bins of 20 ms windows where
/// the clean signal is within 30 dB of its loudest.
pub fn spectral_distortion(clean: &[f32], output: &[f32], rate: usize) -> f64 {
	let n = rate / 50;
	let bins: Vec<Vec<(f64, f64)>> = (2..80_usize) // 100 Hz to 4 kHz in steps of 50 Hz.
		.map(|k| {
			(0..n)
				.map(|i| {
					let window = 0.5 - 0.5 * (TAU * i as f64 / n as f64).cos();
					let (sin, cos) = (TAU * (k * 50 * i) as f64 / rate as f64).sin_cos();
					(window * cos, window * sin)
				})
				.collect()
		})
		.collect();
	let spectra = |signal: &[f32]| -> Vec<f64> {
		let mut powers = Vec::new();
		for frame in signal.chunks_exact(n) {
			for bin in &bins {
				let (re, im) = frame.iter().zip(bin).fold((0.0, 0.0), |(re, im), (x, (c, s))| {
					(re + f64::from(*x) * c, im + f64::from(*x) * s)
				});
				powers.push(re * re + im * im);
			}
		}
		powers
	};
	let (clean, output) = (spectra(clean), spectra(output));
	let floor = clean.iter().copied().fold(0.0, f64::max) * 1e-3;
	let (mut sum, mut count) = (0.0, 0.0);
	for (a, b) in clean.iter().zip(&output).filter(|(a, _)| **a > floor) {
		sum += decibels(*b, *a).max(-40.0).powi(2);
		count += 1.0;
	}
	(sum / f64::max(count, 1.0)).sqrt()
}
