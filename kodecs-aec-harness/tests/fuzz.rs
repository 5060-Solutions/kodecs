//! Replay the fuzzers on stable with fixed edge cases and saved regressions.
#![forbid(unsafe_code)]
use kodecs_aec_harness::{aec_cancel, aec_limiter, aec_ns_agc2, aec_resample};

#[test]
fn replay() {
	for (name, run) in [
		("aec_limiter", aec_limiter as fn(&[u8])),
		("aec_resample", aec_resample),
		("aec_ns_agc2", aec_ns_agc2),
	] {
		run(&[]);
		for rate in 0..3 {
			for sample in [
				0.0,
				0.9,
				1.0,
				-3.0,
				f32::MAX,
				f32::MIN,
				f32::NAN,
				f32::INFINITY,
				f32::NEG_INFINITY,
			] {
				let mut bytes = vec![rate];
				bytes.extend_from_slice(&sample.to_le_bytes());
				run(&bytes);
			}
		}
		let path = std::path::Path::new("../kodecs-aec/fuzz/regressions").join(name);
		if path.try_exists().unwrap() {
			for entry in path.read_dir().unwrap() {
				run(&std::fs::read(entry.unwrap().path()).unwrap());
			}
		}
	}
}

#[test]
fn replay_cancel() {
	aec_cancel(&[]);
	// Each kind of sample for ten frames, with each pace of render, in all formats.
	for formats in 0..9 {
		let mut data = vec![formats, formats % 4];
		for step in 0..80_u8 {
			data.push((step / 10) << 3 | [1, 1, 1, 2, 0, 1, 3, 0, 0, 1][usize::from(step % 10)]);
		}
		aec_cancel(&data);
	}
	// Bits that are NaN, infinite or out of range.
	for bits in [0x7fc0_0000_u32, 0x7f80_0000, 0xff80_0000, 0x4780_0001, 0x7f7f_ffff] {
		let mut data = vec![0, 3, 1];
		data.extend_from_slice(&bits.to_le_bytes().repeat(200));
		aec_cancel(&data);
	}
	let path = std::path::Path::new("../kodecs-aec/fuzz/regressions/aec_cancel");
	if path.try_exists().unwrap() {
		for entry in path.read_dir().unwrap() {
			aec_cancel(&std::fs::read(entry.unwrap().path()).unwrap());
		}
	}
}
