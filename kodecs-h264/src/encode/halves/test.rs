use super::*;
use crate::rng::Rng;

/// Blocks match [`mc::predict`]'s, which filters each from the picture, at every fraction and size,
/// on either side of the padding's edge and the bands', in pictures as small as one macroblock.
#[test]
fn blocks_match_the_interpolation() {
	let mut rng = Rng::new(7);
	let mc = mc::Kernels::detect();
	for (width, height) in [(16, 16), (32, 176), (208, 48)] {
		let mut plane = Plane::new(width, height);
		let mut halves = Halves::new(&plane, Kernels::detect());
		for n in 0..6000 {
			if n % 3000 == 0 {
				plane.data.fill_with(|| rng.next() as u8);
				plane.extend();
				// Interpolating each block of the second.
				halves.reset(&vec![width / 16 * usize::from(n == 0); height / 16], width / 16);
				if height == 48 {
					std::thread::scope(|scope| (0..3).for_each(|_| _ = scope.spawn(|| halves.fill(&plane))));
				}
			}
			let size = [(16, 16), (16, 8), (8, 16), (8, 8)][n / 16 % 4];
			let mut pick = |len: usize, size: usize, fraction: usize| {
				let at = 8 * rng.below(((len - size) / 8 + 1) as u64) as usize;
				// To 8 samples past the padding on either side.
				let reach = (len + 2 * PAD + 16 - size + 1) as u64;
				let to = rng.below(reach) as i32 - PAD as i32 - 8;
				(at, 4 * (to - at as i32) + fraction as i32)
			};
			let (x, mvx) = pick(width, size.0, n % 4);
			let (y, mvy) = pick(height, size.1, n / 4 % 4);
			let mut want = [0; 256];
			mc::predict(&mc, &mut want, 16, &plane, x, y, size.0, size.1, mvx, mvy);
			let mut scratch = [0; 256];
			let got = halves.block(&plane, (x, y), size, [mvx, mvy], &mut scratch);
			let mut out = [0; 256];
			halves.predict(&plane, (x, y), size, [mvx, mvy], &mut out, 16);
			assert!(
				out == want,
				"{size:?} at ({x}, {y}) by ({mvx}, {mvy}) in {width}x{height}"
			);
			for row in 0..size.1 {
				assert_eq!(
					&got.data[row * got.stride..][..size.0],
					&want[16 * row..][..size.0],
					"row {row} of {size:?} at ({x}, {y}) by ({mvx}, {mvy}) in {width}x{height}"
				);
			}
		}
	}
}
