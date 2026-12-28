#![forbid(unsafe_code)]

use super::*;

fn check_cases() {
	for line in include_str!("../mir/cases.txt").lines() {
		let mut words = line.split_whitespace();
		let run = match words.next() {
			Some("quantum") => api::quantum,
			Some("echo") => api::echo,
			other => panic!("no such case {other:?}"),
		};
		let hex = words.next().unwrap();
		let input: Vec<_> = (0..hex.len())
			.step_by(2)
			.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
			.collect();
		let expected: u64 = words.next().unwrap().parse().unwrap();
		assert_ne!(expected, 0);
		assert_eq!(run(&input), expected, "{line}");
	}
	assert_eq!(whole_call(), 10_099_519_162_621_660_796);
}

#[test]
fn matches_interpreter() {
	check_cases();
}

#[test]
fn interpreter_matches_scalar_and_available_avx2_dispatch() {
	assert!(!crate::simd::allow_avx2(false));
	check_cases();
	if crate::simd::allow_avx2(true) {
		check_cases();
	}
	assert!(!crate::simd::allow_avx2(false));
}

#[test]
fn frame_contract() {
	let mut dsp = AudioProcessor::new(Stream::new(FrameRate::Khz16, 2), Stream::new(FrameRate::Khz16, 1)).unwrap();
	let mut mic = [0.25; 160];
	assert_eq!(dsp.process_capture(&mut []), Err(Error::InvalidChannels));
	assert_eq!(
		dsp.process_capture(&mut [&mut mic[..159]]),
		Err(Error::InvalidFrameLength)
	);
	assert_eq!(dsp.process_capture(&mut [&mut mic]).unwrap(), Telemetry::default());
	// The limiter's millisecond comes after the canceller's five.
	assert!(mic[95].abs() < 1e-6);
	assert!(mic[96] > 0.0);
}

/// The interpreter's cases are too short for a delay to be found. This call has that, adaptation,
/// suppression, near-end speech and a delay that jumps, and every build gives the same bits.
fn whole_call() -> u64 {
	let mut seed = 1_u32;
	let mut random = || {
		seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
		seed as i32 as f32 / 2_147_483_648.0
	};
	let far: Vec<f32> = (0..150 * 480)
		.map(|i| if i / 4800 % 3 < 2 { 0.25 * random() } else { 0.0 })
		.collect();
	let stream = Stream::new(FrameRate::Khz48, 2);
	let mut dsp = AudioProcessor::new(stream, stream).unwrap();
	let mut hash = 0xcbf2_9ce4_8422_2325_u64;
	let mut delays = [0.0; 2];
	for frame in 0..150 {
		let lag = if frame < 90 { 960 } else { 4800 };
		let render = &far[480 * frame..][..480];
		let mut bands = [[0.0; 480]; 2];
		let [a, b] = &mut bands;
		dsp.process_render(&[render, render], &mut [a, b]).unwrap();
		let mut planes = [[0.0; 480]; 2];
		for (i, plane) in planes.iter_mut().enumerate() {
			for (at, x) in plane.iter_mut().enumerate() {
				let heard = |back: usize| (480 * frame + at).checked_sub(back).map_or(0.0, |at| far[at]);
				let near = if frame % 50 > 40 { 0.1 * random() } else { 0.0 };
				*x = 0.5 * heard(lag) + 0.125 * heard(lag + 700 + 90 * i) + near + 0.0005 * random();
			}
		}
		let [l, r] = &mut planes;
		delays[frame / 90] = dsp.process_capture(&mut [l, r]).unwrap().delay_ms;
		for x in bands.as_flattened().iter().chain(planes.as_flattened()) {
			hash = (hash ^ u64::from(x.to_bits())).wrapping_mul(0x100_0000_01b3);
		}
	}
	assert!(
		(delays[0] - 20.0).abs() < 1.0 && (delays[1] - 100.0).abs() < 1.0,
		"{delays:?}"
	);
	hash
}
