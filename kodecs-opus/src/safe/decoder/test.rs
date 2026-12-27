use super::*;

/// No packet makes SILK fail, so leave its control unconfigured (0 internal channels) to force it.
#[test]
fn silk_failure_is_fatal_only_for_a_received_frame() {
	let mut stream = Stream::new(SampleRate::try_from(48_000).unwrap(), 2).unwrap();
	let data = [0; 8];
	for (coded, fec, expected) in [
		(true, false, Err(Error::Internal)),
		(true, true, Ok(())),
		(false, false, Ok(())),
	] {
		// 5 ms takes the path that decodes 10 ms aside.
		for samples in [240, 960] {
			let mut range = coded.then(|| range::Decoder::new(&data));
			let mut pcm = vec![1.0; samples * 2];
			let result = stream.decode_silk(range.as_mut(), &mut pcm, samples, fec);
			assert_eq!(result, expected, "coded={coded} fec={fec} samples={samples}");
			if expected.is_ok() {
				assert!(pcm.iter().all(|&sample| sample == 0.0), "coded={coded} fec={fec}");
			}
		}
	}
}
