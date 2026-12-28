#![forbid(unsafe_code)]
use kodecs_yuv::*;

#[test]
fn rejects_invalid_layout_without_writing() {
	let mut output = [9u8; 16];
	let before = output;
	let result = to_rgb(
		Size(3, 2),
		Yuv::I420(Plane(&[0; 6][..], 3), Plane(&[128; 2][..], 1), Plane(&[128; 2][..], 1)),
		Plane(&mut output, 12),
		Packed::Rgba,
		Color(Matrix::Bt601, Range::Limited),
	);
	assert_eq!(result, Err(Error::Dimensions));
	assert_eq!(output, before);
}

#[test]
fn i420_nv12_interleave_with_padding() {
	let y = [16, 32, 48, 64, 80, 96, 112, 128];
	let u = [90, 100];
	let v = [140, 150];
	let mut uv = [0; 6];
	repack(
		Size(4, 2),
		Yuv::I420(Plane(&y[..], 4), Plane(&u[..], 2), Plane(&v[..], 2)),
		Yuv::Nv12(Plane(&mut [0; 8], 4), Plane(&mut uv, 6)),
	)
	.unwrap();
	assert_eq!(&uv[..4], &[90, 140, 100, 150]);
}

#[test]
fn conversion_matches_f64_for_neutral() {
	let mut rgba = [0u8; 16];
	to_rgb(
		Size(2, 2),
		Yuv::I420(Plane(&[128; 4][..], 2), Plane(&[128][..], 1), Plane(&[128][..], 1)),
		Plane(&mut rgba, 8),
		Packed::Rgba,
		Color(Matrix::Bt709, Range::Full),
	)
	.unwrap();
	assert_eq!(&rgba[..4], &[128, 128, 128, 255]);
}

#[test]
fn validate_all_planes_before_writing() {
	let color = Color(Matrix::Bt709, Range::Limited);
	let mut y = [5; 4];
	let mut u = [6];
	let mut v = [7];
	for (size, stride, len, expected) in [
		(Size(2, 2), 5, 1, Error::Stride),
		(Size(2, 2), usize::MAX, 1, Error::Buffer),
		(Size(2, 2), 6, 0, Error::Buffer),
		(Size(2, 1), 6, 1, Error::Dimensions),
		(Size(0, 2), 6, 1, Error::Dimensions),
	] {
		assert_eq!(
			from_rgb(
				size,
				Plane(&[0; 12], stride),
				Packed::Rgb,
				Yuv::I420(Plane(&mut y, 2), Plane(&mut u, 1), Plane(&mut v[..len], 1)),
				color
			),
			Err(expected)
		);
		assert_eq!((y, u, v), ([5; 4], [6], [7]));
	}
}

#[test]
fn scaler_validates_before_writing() {
	let filter = Filter::Bilinear;
	for bad in [Size(0, 2), Size(2, 0), Size((1 << 24) + 1, 2), Size(2, usize::MAX)] {
		assert_eq!(Scaler::new(bad, Size(2, 2), filter).err(), Some(Error::Dimensions));
		assert_eq!(Scaler::new(Size(2, 2), bad, filter).err(), Some(Error::Dimensions));
	}
	let mut scaler = Scaler::new(Size(2, 2), Size(2, 2), filter).unwrap();
	let (mut y, mut u, mut v, mut uv) = ([5; 4], [6], [7], [8; 2]);
	let input = Yuv::Nv12(Plane(&[16; 4][..], 2), Plane(&[128; 2][..], 2));
	let planar = Yuv::I420(Plane(&mut y[..], 2), Plane(&mut u, 1), Plane(&mut v, 1));
	assert_eq!(scaler.scale(input, planar), Err(Error::Format));
	let short = Yuv::Nv12(Plane(&mut y[..], 2), Plane(&mut uv[..1], 2));
	assert_eq!(scaler.scale(input, short), Err(Error::Buffer));
	assert_eq!(
		scaler.scale_packed(Plane(&[1; 16], 8), Plane(&mut y, 8), Packed::Rgba),
		Err(Error::Buffer)
	);
	// 4:2:0 has no odd sides, though packed pixels do.
	let mut odd = Scaler::new(Size(3, 2), Size(1, 1), filter).unwrap();
	let output = Yuv::Nv12(Plane(&mut y[..], 2), Plane(&mut uv, 2));
	assert_eq!(odd.scale(input, output), Err(Error::Dimensions));
	assert_eq!((y, u, v, uv), ([5; 4], [6], [7], [8; 2]));
	let mut pixel = [0; 3];
	odd.scale_packed(Plane(&[9; 18], 9), Plane(&mut pixel, 3), Packed::Rgb)
		.unwrap();
	assert_eq!(pixel, [9; 3]);

	// A one-row image may have an arbitrary stride. Do not multiply it by the band size.
	let mut pixel = [0; 3];
	let mut scaler = Scaler::new(Size(1, 1), Size(1, 1), filter).unwrap();
	scaler
		.scale_packed(
			Plane(&[4, 17, 36], usize::MAX),
			Plane(&mut pixel, usize::MAX),
			Packed::Rgb,
		)
		.unwrap();
	assert_eq!(pixel, [4, 17, 36]);
}

#[test]
fn yuyv_allows_odd_height_and_averages_vertical_pairs() {
	let src = Yuv::Yuyv(Plane(&[16, 0, 17, 255, 55, 18, 1, 19, 252][..], 5));
	let mut y = [0; 4];
	let mut u = [0];
	let mut v = [0];
	let mut rgb = [0; 6];
	let color = Color(Matrix::Bt601, Range::Full);
	to_rgb(Size(2, 1), src, Plane(&mut rgb, 6), Packed::Rgb, color).unwrap();
	assert_eq!(
		to_rgb(Size(1, 2), src, Plane(&mut rgb, 6), Packed::Rgb, color),
		Err(Error::Dimensions)
	);
	repack(
		Size(2, 2),
		src,
		Yuv::I420(Plane(&mut y, 2), Plane(&mut u, 1), Plane(&mut v, 1)),
	)
	.unwrap();
	assert_eq!((y, u, v), ([16, 17, 18, 19], [1], [254]));
}

/// Compares the kernels with plain loops at widths around their block of 32 pixels.
#[test]
fn repack_matches_scalar() {
	for width in [2, 14, 30, 32, 34, 62, 64, 66, 130] {
		let size = Size(width, 4);
		let half = width / 2;
		let byte = |i: usize| (i * 151 + i / 7 * 31) as u8;
		let y: Vec<u8> = (0..4 * width).map(byte).collect();
		let u: Vec<u8> = (0..2 * half).map(|i| byte(i + 1000)).collect();
		let v: Vec<u8> = (0..2 * half).map(|i| byte(i + 3000)).collect();
		let uv: Vec<u8> = u.iter().zip(&v).flat_map(|(&u, &v)| [u, v]).collect();
		let (mut a, mut b, mut c, mut d) = (
			vec![0; 4 * width],
			vec![0; 2 * half],
			vec![0; 2 * half],
			vec![0; 2 * width],
		);
		let i420 = Yuv::I420(Plane(&y[..], width), Plane(&u, half), Plane(&v, half));
		repack(size, i420, Yuv::Nv12(Plane(&mut a, width), Plane(&mut d, width))).unwrap();
		assert_eq!((&a, &d), (&y, &uv));
		a.fill(0);
		let nv12 = Yuv::Nv12(Plane(&y[..], width), Plane(&uv, width));
		let planar = Yuv::I420(Plane(&mut a[..], width), Plane(&mut b, half), Plane(&mut c, half));
		repack(size, nv12, planar).unwrap();
		assert_eq!((&a, &b, &c), (&y, &u, &v));

		let yuyv: Vec<u8> = (0..8 * width).map(byte).collect();
		let luma: Vec<u8> = yuyv.iter().copied().step_by(2).collect();
		let chroma: Vec<u8> = (0..2 * width)
			.map(|i| {
				let at = i / width * 4 * width + i % width * 2 + 1;
				u8::midpoint(yuyv[at], yuyv[at + 2 * width]) + (yuyv[at] ^ yuyv[at + 2 * width]) % 2
			})
			.collect();
		let packed = Yuv::Yuyv(Plane(&yuyv[..], 2 * width));
		let planar = Yuv::I420(Plane(&mut a[..], width), Plane(&mut b, half), Plane(&mut c, half));
		repack(size, packed, planar).unwrap();
		let pairs: Vec<u8> = b.iter().zip(&c).flat_map(|(&u, &v)| [u, v]).collect();
		assert_eq!((&a, &pairs), (&luma, &chroma));
		repack(size, packed, Yuv::Nv12(Plane(&mut a, width), Plane(&mut d, width))).unwrap();
		assert_eq!((&a, &d), (&luma, &chroma));
	}
}
