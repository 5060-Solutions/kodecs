//! SILK's kernels on fixed input, for [`crate::internals`].

use crate::api::{Analysis, ApiRate, Indices, Rate, Resampler, SignalType, quantize_frame, quantizer_state};
use crate::safe::math::noise;

/// A kernel's call, owning its input and output.
pub(crate) type Run = Box<dyn FnMut() -> u64>;

/// Samples in a 20 ms frame at 16 kHz, which the quantizer codes a call.
pub(crate) const NSQ: usize = 320;
/// Input samples the encoder's resampler takes a call: 20 ms at 48 kHz, to 16 kHz.
pub(crate) const RESAMPLE: usize = 960;

/// The delayed-decision quantizer on a voiced 20 ms wideband frame, with 4 paths, warping, and
/// order-24 noise shaping, as the encoder at its default complexity runs it.
pub(crate) fn nsq_del_dec() -> Run {
	let mut rng = Rng(0x5eed);
	let (analysis, indices) = frame(&mut rng);
	let mut x = [0f32; NSQ];
	input(&mut rng, &mut x, analysis.pitch_l[0]);
	let mut state = quantizer_state();
	Box::new(move || {
		let mut indices = indices;
		let pulses =
			quantize_frame(Rate::Khz16, 10, &analysis, &mut indices, &mut state, &x).expect("the input is a frame");
		pulses.iter().map(|&p| i64::from(p)).sum::<i64>() as u64
	})
}

/// The encoder's resampler from 48 to 16 kHz over a 20 ms frame.
pub(crate) fn resample() -> Run {
	let input: Vec<i16> = noise(RESAMPLE, 9).iter().map(|&v| (v * 16384.0) as i16).collect();
	let mut out = vec![0i16; RESAMPLE / 3];
	let mut resampler = Resampler::for_encoder(ApiRate::Khz48, Rate::Khz16);
	Box::new(move || {
		resampler.process(&mut out, &input);
		out.iter().map(|&s| i64::from(s)).sum::<i64>() as u64
	})
}

/// A xorshift generator from a seed, so the parameters are reproducible.
struct Rng(u32);

impl Rng {
	/// The next 32 random bits.
	fn next(&mut self) -> u32 {
		self.0 ^= self.0 << 13;
		self.0 ^= self.0 >> 17;
		self.0 ^= self.0 << 5;
		self.0
	}

	/// Uniform in `low..=high`.
	fn int(&mut self, low: i32, high: i32) -> i32 {
		low + (self.next() % (high - low + 1) as u32) as i32
	}

	/// Uniform in `low..high`.
	fn float(&mut self, low: f32, high: f32) -> f32 {
		low + (high - low) * (self.next() >> 8) as f32 / (1 << 24) as f32
	}
}

/// Random but plausible parameters of a voiced 20 ms wideband frame.
fn frame(rng: &mut Rng) -> (Analysis, Indices) {
	let indices = Indices {
		gains: [0; 4],
		ltp: [0; 4],
		nlsf: [0; 17],
		lag: 0,
		contour: 0,
		signal_type: SignalType::Voiced,
		quant_offset_type: rng.int(0, 1) as usize,
		nlsf_interp_q2: if rng.int(0, 1) == 0 { 4 } else { rng.int(0, 3) },
		per_index: 0,
		ltp_scale: rng.int(0, 2) as usize,
		seed: rng.int(0, 3),
	};
	let mut analysis = Analysis {
		pred_coef: [[0.0; 16]; 2],
		ar: [[0.0; 24]; 4],
		gains: [0.0; 4],
		ltp_coef: [[0.0; 5]; 4],
		pitch_l: [0; 4],
		lf_ma_shp: [0.0; 4],
		lf_ar_shp: [0.0; 4],
		tilt: [0.0; 4],
		harm_shape_gain: [0.0; 4],
		res_nrg: [0.0; 4],
		gains_unq_q16: [0; 4],
		lambda: 0.0,
		input_quality: 0.0,
		coding_quality: 0.0,
		pred_gain: 0.0,
		ltp_pred_cod_gain: 0.0,
		last_gain_index_prev: 0,
	};
	for coef in &mut analysis.pred_coef {
		for (i, coef) in coef.iter_mut().enumerate() {
			let q12 = if i == 0 { rng.int(1200, 2400) } else { rng.int(-80, 80) };
			*coef = q12 as f32 / 4096.0;
		}
	}
	let base_lag = rng.int(2 * 16 + 3, 18 * 16 - 3);
	for k in 0..4 {
		let gain_q16 = 64 * rng.int(50 << 10, 300 << 10);
		analysis.gains[k] = gain_q16 as f32 / 65536.0;
		analysis.pitch_l[k] = (base_lag + rng.int(-2, 2)).clamp(2 * 16, 18 * 16);
		for (j, base) in [120, 1600, 0, 1600, 120].into_iter().enumerate() {
			let q14 = if j == 2 {
				rng.int(4900, 8200)
			} else {
				base + rng.int(-500, 500)
			};
			analysis.ltp_coef[k][j] = q14 as f32 / 16384.0;
		}
		analysis.harm_shape_gain[k] = rng.float(0.0, 0.5);
		for coef in &mut analysis.ar[k] {
			*coef = rng.float(-0.1, 0.1);
		}
		analysis.lf_ma_shp[k] = rng.float(-0.9, -0.5);
		analysis.lf_ar_shp[k] = rng.float(0.5, 0.9);
		analysis.tilt[k] = rng.float(-0.3, 0.0);
	}
	// Sometimes past 2.0, where the quantizer biases toward zero by more than a pulse.
	analysis.lambda = if rng.int(0, 3) == 0 {
		rng.float(2.0, 3.0)
	} else {
		rng.float(0.8, 1.6)
	};
	(analysis, indices)
}

/// A voiced-like input: a pitch pulse train through a resonance, plus noise.
fn input(rng: &mut Rng, x: &mut [f32], period: i32) {
	let mut state = [0f32; 2];
	for (n, x) in x.iter_mut().enumerate() {
		let pulse = if n as i32 % period == 0 { 8000.0 } else { 0.0 };
		let y = pulse + rng.float(-300.0, 300.0) + 1.6 * state[0] - 0.8 * state[1];
		state = [y, state[0]];
		*x = y.clamp(-30000.0, 30000.0);
	}
}
