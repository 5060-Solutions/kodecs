//! Stream synthetic I420 frames through the encoder and decoder.
use kodecs_h264::{Decoder, Encoder, Picture, PlaneRef, Yuv420, encode};

fn i420(picture: &Picture) -> Vec<u8> {
	let mut pixels = Vec::new();
	let Yuv420 { y, cb, cr } = picture.planes();
	for plane in [y, cb, cr] {
		// The last row ends at width, without trailing padding.
		for row in plane.data.chunks(plane.stride) {
			pixels.extend_from_slice(&row[..plane.width]);
		}
	}
	pixels
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
	const WIDTH: usize = 32;
	const HEIGHT: usize = 24;
	let mut config = encode::Config::new(WIDTH as u32, HEIGHT as u32, (30, 1));
	config.video_signal = Some(encode::Signal::LIMITED_BT709);
	let mut encoder = Encoder::new(config)?;
	let mut decoder = Decoder::new();
	let mut out = Vec::new();
	let mut expected = Vec::new();
	let mut decoded = Vec::new();

	for frame in 0..3 {
		if frame == 1 {
			encoder.set_rate(encode::Rate::Quantizer(30))?;
		}
		let y: [u8; WIDTH * HEIGHT] = std::array::from_fn(|i| 16 + ((i + frame * 7) % 220) as u8);
		let cb = [96 + frame as u8; WIDTH * HEIGHT / 4];
		let cr = [160 - frame as u8; WIDTH * HEIGHT / 4];
		let chroma = |data| PlaneRef {
			data,
			stride: WIDTH / 2,
			width: WIDTH / 2,
			height: HEIGHT / 2,
		};
		let input = Yuv420 {
			y: PlaneRef {
				data: &y,
				stride: WIDTH,
				width: WIDTH,
				height: HEIGHT,
			},
			cb: chroma(&cb),
			cr: chroma(&cr),
		};

		out.clear();
		let encoded = encoder.encode(input, false, &mut out)?;
		assert_eq!(encoded.keyframe, frame == 0);
		// Encoding is lossy. The decoder must reproduce the encoder's reconstruction.
		expected.push(i420(encoder.reconstruction()));

		let unit = decoder.decode_access_unit(&out, frame as u64)?;
		if unit.lost.is_some() || unit.abandoned.is_some() {
			// A live receiver would ask the sender for a keyframe, and go on decoding.
			return Err(format!("lost a picture: {unit:?}").into());
		}
		while let Some(picture) = decoder.next_picture() {
			decoded.push(i420(picture));
		}
	}
	if let Some(tag) = decoder.flush() {
		return Err(format!("picture {tag} is incomplete").into());
	}
	while let Some(picture) = decoder.next_picture() {
		decoded.push(i420(picture));
	}
	assert_eq!(decoded, expected);
	println!("{} I420 pictures matched the encoder bit for bit", decoded.len());
	Ok(())
}

#[test]
fn roundtrip() -> Result<(), Box<dyn std::error::Error>> {
	main()
}
