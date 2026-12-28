use super::*;

#[test]
fn bitrate_defaults_from_the_rate_and_clamps() {
	let mut encoder = Encoder::new(48_000, 2, Application::Voip).unwrap();
	// 60 per 2.5 ms frame, plus the rate per channel, until a frame is encoded.
	assert_eq!(encoder.bitrate().unwrap(), 60 * 400 + 96_000);
	encoder.set_bitrate(32_000).unwrap();
	assert_eq!(encoder.bitrate().unwrap(), 32_000);
	encoder.set_bitrate(1).unwrap();
	assert_eq!(encoder.bitrate().unwrap(), 500);
	assert_eq!(encoder.set_bitrate(0), Err(Error::BadArg));
	assert_eq!(encoder.lookahead().unwrap(), 120 + 192);
}

#[test]
fn rejects_bad_arguments() {
	assert_eq!(Encoder::new(44_100, 2, Application::Audio).err(), Some(Error::BadArg));
	assert_eq!(Encoder::new(48_000, 3, Application::Audio).err(), Some(Error::BadArg));

	let mut encoder = Encoder::new(48_000, 2, Application::Audio).unwrap();
	let mut packet = [0u8; 4000];
	// Not a whole number of stereo frames.
	assert_eq!(encoder.encode_float(&[0.0; 3], &mut packet), Err(Error::BadArg));
	// Not an Opus frame duration.
	assert_eq!(encoder.encode_float(&[0.0; 100 * 2], &mut packet), Err(Error::BadArg));
	assert_eq!(encoder.encode_float(&[0.0; 5760 * 4], &mut packet), Err(Error::BadArg));
	// 120 ms is the longest frame Opus codes.
	assert!(encoder.encode_float(&[0.0; 5760 * 2], &mut packet).is_ok());
	assert_eq!(encoder.encode_float(&[0.0; 960 * 2], &mut []), Err(Error::BadArg));

	// A rejected bitrate keeps the last one.
	encoder.set_bitrate(64_000).unwrap();
	assert_eq!(encoder.set_bitrate(i32::MAX as u32 + 1), Err(Error::BadArg));
	assert_eq!(encoder.bitrate(), Ok(64_000));
}
