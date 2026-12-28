use super::*;
use crate::rng::Rng;

/// Every macroblock's samples are the frame's, or past it those of its last column and row.
#[test]
fn sources_repeat_the_edges() {
	let mut rng = Rng::new(11);
	for (width, height) in [(16, 16), (2, 2), (48, 34), (62, 32), (36, 20)] {
		let planes = [0, 1, 1].map(|shift| {
			let (width, height) = (width >> shift, height >> shift);
			let stride = width + rng.below(9) as usize;
			let data: Vec<u8> = (0..stride * (height - 1) + width).map(|_| rng.next() as u8).collect();
			(data, stride, width, height)
		});
		let frame = planes.each_ref().map(|&(ref data, stride, width, height)| PlaneRef {
			data,
			stride,
			width,
			height,
		});
		let [y, cb, cr] = frame;
		let planes = Yuv420 { y, cb, cr };
		let src = Source::new(planes, (width, height)).unwrap();
		for (index, (plane, size)) in frame.iter().zip([16usize, 8, 8]).enumerate() {
			for y in 0..plane.height.next_multiple_of(size) {
				for x in 0..plane.width.next_multiple_of(size) {
					let want = plane.data[y.min(plane.height - 1) * plane.stride + x.min(plane.width - 1)];
					assert_eq!(src.block(index, x, y).data[0], want, "({x}, {y}) of plane {index}");
					// From its macroblock's corner too.
					let corner = src.block(index, x / size * size, y / size * size);
					assert_eq!(corner.data[y % size * corner.stride + x % size], want);
				}
			}
		}
		assert_eq!(Source::new(planes, (width + 2, height)).err(), Some(Error::Range));
	}
}
