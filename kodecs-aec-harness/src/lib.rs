//! Inputs shared by the stable regression replay and libFuzzer.
#![forbid(unsafe_code)]

use kodecs_aec::{BandSplitter, Error, FrameRate, Limiter, Resampler};

fn samples(data: &[u8]) -> (FrameRate, [f32; 480]) {
	let rate = match data.first().copied().unwrap_or(0) % 3 {
		0 => FrameRate::Khz16,
		1 => FrameRate::Khz32,
		_ => FrameRate::Khz48,
	};
	let mut input = [0.0; 480];
	for (x, bytes) in input
		.iter_mut()
		.zip(data.get(1..).unwrap_or_default().as_chunks::<4>().0.iter().cycle())
	{
		*x = f32::from_le_bytes(*bytes);
	}
	(rate, input)
}

/// Exercise both low-band resampling and complete reconstruction.
pub fn aec_resample(data: &[u8]) {
	let (rate, input) = samples(data);
	let n = rate.frame_samples();
	let input = &input[..n];
	let mut bank = BandSplitter::new(rate);
	let mut bands = [0.0; 480];
	let mut output = [0.0; 480];
	let result = bank.split(input, &mut bands[..n]);
	if let Some(sample) = input.iter().find(|x| !x.is_finite() || x.abs() > f32::MAX / 2048.0) {
		assert_eq!(
			result,
			Err(if sample.is_finite() {
				Error::OutOfRange
			} else {
				Error::NonFinite
			})
		);
		return;
	}
	result.unwrap();
	assert!(bands.iter().all(|x| x.is_finite()));
	let mut low = [0.0; 160];
	let mut down = Resampler::downsample(rate);
	let mut upsampler = Resampler::upsample(rate);
	down.process(input, &mut low).unwrap();
	assert_eq!(low, bands[..160]);
	// A finite near-MAX input may produce bands outside the public input range.
	if bands.iter().all(|x| x.abs() <= f32::MAX / 2048.0) {
		bank.synthesize(&bands[..n], &mut output[..n]).unwrap();
		assert!(output.iter().all(|x| x.is_finite()));
		upsampler.process(&low, &mut output[..n]).unwrap();
		assert!(output.iter().all(|x| x.is_finite()));
	}
}

/// Exercise linked stereo limiting, including the lookahead tail.
pub fn aec_limiter(data: &[u8]) {
	let (rate, mut left) = samples(data);
	let mut right = left;
	right[..rate.frame_samples()].reverse();
	let mut limiter = Limiter::new(rate, 2).unwrap();
	let left = &mut left[..rate.frame_samples()];
	let right = &mut right[..rate.frame_samples()];
	let finite = left.iter().all(|x| x.is_finite());
	let crossed = left.iter().any(|x| x.abs() > 0.9);
	let result = limiter.process(&mut [left, right]);
	if !finite {
		assert_eq!(result, Err(Error::NonFinite));
		return;
	}
	assert_eq!(result, Ok(crossed));
	assert!(left.iter().chain(right.iter()).all(|x| x.abs() < 1.0));
	left.fill(0.0);
	right.fill(0.0);
	assert_eq!(limiter.process(&mut [left, right]), Ok(false));
	assert!(left.iter().chain(right.iter()).all(|x| x.abs() < 1.0));
}
