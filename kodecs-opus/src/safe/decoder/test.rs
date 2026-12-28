use super::*;

#[test]
fn rejects_bad_arguments() {
	assert_eq!(Mapping::family0(3).err(), Some(Error::BadArg));
	// More coupled streams than streams.
	let mapping = Mapping {
		streams: 1,
		coupled: 2,
		table: vec![0, 1],
	};
	assert_eq!(Decoder::new(48_000, &mapping).err(), Some(Error::BadArg));

	let mut decoder = Decoder::new(48_000, &Mapping::family0(2).unwrap()).unwrap();
	assert_eq!(
		decoder.decode_float(&[0xff; 3], &mut [0.0; 5760 * 2]),
		Err(Error::InvalidPacket)
	);
	// A loss conceals as much as `pcm` holds, up to 120 ms.
	let mut long = [0.0f32; 9600 * 2];
	assert_eq!(decoder.decode_float(&[], &mut long).unwrap(), 5760);
}
