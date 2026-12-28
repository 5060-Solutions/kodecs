//! Replay both fuzzers on stable with fixed edge cases and saved regressions.
#![forbid(unsafe_code)]
use kodecs_aec_harness::{aec_limiter, aec_resample};

#[test]
fn replay() {
	for (name, run) in [
		("aec_limiter", aec_limiter as fn(&[u8])),
		("aec_resample", aec_resample),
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
