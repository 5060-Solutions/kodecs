#![forbid(unsafe_code)]

use super::*;

#[test]
fn matches_interpreter() {
	for line in include_str!("../mir/cases.txt").lines() {
		let mut words = line.split_whitespace();
		assert_eq!(words.next(), Some("quantum"));
		let hex = words.next().unwrap();
		let input: Vec<_> = (0..hex.len())
			.step_by(2)
			.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
			.collect();
		let expected: u64 = words.next().unwrap().parse().unwrap();
		assert_ne!(expected, 0);
		assert_eq!(api::quantum(&input), expected);
	}
}

#[test]
fn interpreter_matches_scalar_and_available_avx2_dispatch() {
	for line in include_str!("../mir/cases.txt").lines() {
		let mut words = line.split_whitespace();
		assert_eq!(words.next(), Some("quantum"));
		let hex = words.next().unwrap();
		let input: Vec<_> = (0..hex.len())
			.step_by(2)
			.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
			.collect();
		let expected: u64 = words.next().unwrap().parse().unwrap();
		assert!(!crate::simd::allow_avx2(false));
		assert_eq!(api::quantum(&input), expected);
		if crate::simd::allow_avx2(true) {
			assert_eq!(api::quantum(&input), expected);
		}
		assert!(!crate::simd::allow_avx2(false));
	}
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
	assert!(mic[16] > 0.0);
}
