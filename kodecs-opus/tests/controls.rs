use kodecs_opus::{Application, Bandwidth, Encoder, Error, packet};

#[test]
fn speech_controls_and_packet_duration() {
	let mut enc = Encoder::new(48000, 1, Application::Voip).unwrap();
	assert_eq!(enc.set_complexity(11), Err(Error::BadArg));
	enc.set_max_bandwidth(Bandwidth::Wide);
	let mut buf = [0; 4000];
	for level in [0, 5, 10] {
		enc.set_complexity(level).unwrap();
		enc.reset().unwrap();
		let len = enc.encode(&[0; 960], &mut buf).unwrap();
		assert_eq!(packet::samples(&buf[..len], 48000), Ok(960));
		assert_eq!(packet::samples(&buf[..len], 16000), Ok(320));
	}
	assert!(packet::samples(&[], 48000).is_err());
	assert!(packet::samples(&[3], 48000).is_err());
}
