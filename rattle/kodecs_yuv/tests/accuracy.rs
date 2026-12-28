#![forbid(unsafe_code)]

use kodecs_yuv::*;

#[derive(Default)]
struct Errors {
	max: [u8; 3],
	sum: u64,
	count: u64,
}

impl Errors {
	fn sample(&mut self, channel: usize, actual: u8, reference: f64) {
		let error = actual.abs_diff(reference.round().clamp(0., 255.) as u8);
		self.max[channel] = self.max[channel].max(error);
		self.sum += u64::from(error).pow(2);
		self.count += 1;
		assert!(error <= 1, "channel {channel}, got {actual} for {reference}");
	}

	fn report(&self, label: &str) {
		let psnr = 10. * (255. * 255. * self.count as f64 / self.sum as f64).log10();
		eprintln!("{label} {:?} {psnr:.2} dB over {} samples", self.max, self.count);
	}
}

fn pixels(n: usize, mut seed: u32) -> Vec<u8> {
	(0..n)
		.map(|_| {
			seed ^= seed << 13;
			seed ^= seed >> 17;
			seed ^= seed << 5;
			seed as u8
		})
		.collect()
}

fn padding(data: &[u8], width: usize, stride: usize) {
	for row in data.chunks(stride) {
		assert!(row[width..].iter().all(|&b| b == 77))
	}
}

// Derive the matrix directly from the ITU luma weights. Cover the residual
// vector cases, odd byte strides and a final row without padding.
#[test]
fn color() {
	for (matrix, kr, kb) in [
		(Matrix::Bt601, 0.299, 0.114),
		(Matrix::Bt709, 0.2126, 0.0722),
		(Matrix::Bt2020, 0.2627, 0.0593),
	] {
		for (range, black, ys, cs) in [(Range::Limited, 16., 219., 224.), (Range::Full, 0., 255., 255.)] {
			let color = Color(matrix, range);
			let kg = 1. - kr - kb;
			let mut enc = Errors::default();
			let mut dec = Errors::default();
			for (order, bpp, red) in [(Packed::Rgb, 3, 0), (Packed::Rgba, 4, 0), (Packed::Bgra, 4, 2)] {
				for w in [2, 4, 6, 8, 34, 68, 134] {
					for format in 0..3 {
						let rows = if format == 2 { 1 } else { 2 };
						let h = if rows == 1 { 17 } else { 18 };
						let size = Size(w, h);
						let stride = w * bpp + 3;
						let bytes = pixels(stride * h - 3, 129 + w as u32);
						let mut y = vec![77; (w + 1) * h - 1];
						let mut u = vec![77; (w / 2 + 2) * (h / rows) - 2];
						let mut v = vec![77; (w / 2 + 4) * (h / rows) - 4];
						let mut uv = vec![77; (w + 3) * (h / rows) - 3];
						let mut packed = vec![77; (2 * w + 1) * h - 1];
						let dst: Yuv<&mut [u8]> = match format {
							0 => Yuv::I420(Plane(&mut y, w + 1), Plane(&mut u, w / 2 + 2), Plane(&mut v, w / 2 + 4)),
							1 => Yuv::Nv12(Plane(&mut y, w + 1), Plane(&mut uv, w + 3)),
							_ => Yuv::Yuyv(Plane(&mut packed, 2 * w + 1)),
						};
						from_rgb(size, Plane(&bytes, stride), order, dst, color).unwrap();
						padding(&y, w, w + 1);
						padding(&u, w / 2, w / 2 + 2);
						padding(&v, w / 2, w / 2 + 4);
						padding(&uv, w, w + 3);
						padding(&packed, 2 * w, 2 * w + 1);
						let mut back = vec![77; bytes.len()];
						let src: Yuv<&[u8]> = match format {
							0 => Yuv::I420(Plane(&y, w + 1), Plane(&u, w / 2 + 2), Plane(&v, w / 2 + 4)),
							1 => Yuv::Nv12(Plane(&y, w + 1), Plane(&uv, w + 3)),
							_ => Yuv::Yuyv(Plane(&packed, 2 * w + 1)),
						};
						to_rgb(size, src, Plane(&mut back, stride), order, color).unwrap();
						padding(&back, w * bpp, stride);
						for j in (0..h).step_by(rows) {
							for i in (0..w).step_by(2) {
								let pos = j * (2 * w + 1) + 2 * i;
								let at = j / rows * (w + 3) + i;
								let (cb, cr) = match format {
									0 => (u[j / rows * (w / 2 + 2) + i / 2], v[j / rows * (w / 2 + 4) + i / 2]),
									1 => (uv[at], uv[at + 1]),
									_ => (packed[pos + 1], packed[pos + 3]),
								};
								let mut su = 0.;
								let mut sv = 0.;
								for row in j..j + rows {
									for col in i..i + 2 {
										let start = row * stride + col * bpp;
										let [r, g, b] = [red, 1, 2 - red].map(|k| f64::from(bytes[start + k]));
										let luma = kr * r + kg * g + kb * b;
										su += (b - luma) / (2. * (1. - kb));
										sv += (r - luma) / (2. * (1. - kr));
										let actual = if format == 2 {
											packed[pos + 2 * (col - i)]
										} else {
											y[row * (w + 1) + col]
										};
										enc.sample(0, actual, black + ys * luma / 255.);
										let l = (f64::from(actual) - black) * 255. / ys;
										let r = l + 2. * (1. - kr) * (f64::from(cr) - 128.) * 255. / cs;
										let b = l + 2. * (1. - kb) * (f64::from(cb) - 128.) * 255. / cs;
										let g = (l - kr * r - kb * b) / kg;
										for (ch, offset) in [red, 1, 2 - red].into_iter().enumerate() {
											dec.sample(ch, back[start + offset], [r, g, b][ch]);
										}
										if bpp == 4 {
											assert_eq!(back[start + 3], 255)
										}
									}
								}
								let factor = cs / (255. * (2 * rows) as f64);
								enc.sample(1, cb, 128. + su * factor);
								enc.sample(2, cr, 128. + sv * factor);
							}
						}
					}
				}
			}
			enc.report(&format!("{color:?} YUV"));
			dec.report(&format!("{color:?} RGB"));
		}
	}
}

/// A kernel as wide as the reduction, cut off at the borders and made to add up to one.
fn weights(x: usize, src: usize, dst: usize, filter: Filter) -> Vec<(usize, f64)> {
	if src == dst {
		return vec![(x, 1.)];
	}
	let sample = (src as f64 / dst as f64).max(1.);
	let centre = (x as f64 + 0.5) * src as f64 / dst as f64;
	let kernel = |t: f64| match filter {
		Filter::Bilinear => (1. - t).max(0.),
		_ if t < 1. => 1.5 * t.powi(3) - 2.5 * t.powi(2) + 1.,
		_ if t < 2. => -0.5 * t.powi(3) + 2.5 * t.powi(2) - 4. * t + 2.,
		_ => 0.,
	};
	let all: Vec<_> = (0..src)
		.map(|i| (i, kernel((i as f64 + 0.5 - centre).abs() / sample)))
		.filter(|w| w.1 != 0.)
		.collect();
	let total: f64 = all.iter().map(|w| w.1).sum();
	all.into_iter().map(|(i, w)| (i, w / total)).collect()
}

/// Check one plane of interleaved channels, and that its padding is untouched.
fn check_plane(
	errors: &mut Errors,
	(src, src_size, src_stride): (&[u8], Size, usize),
	(dst, dst_size, dst_stride): (&[u8], Size, usize),
	channels: usize,
	filter: Filter,
) {
	padding(dst, dst_size.0 * channels, dst_stride);
	let across: Vec<_> = (0..dst_size.0)
		.map(|x| weights(x, src_size.0, dst_size.0, filter))
		.collect();
	for y in 0..dst_size.1 {
		let down = weights(y, src_size.1, dst_size.1, filter);
		for (x, across) in across.iter().enumerate() {
			for channel in 0..channels {
				let mut sum = 0.;
				for (sy, wy) in &down {
					for (sx, wx) in across {
						sum += wy * wx * f64::from(src[sy * src_stride + sx * channels + channel]);
					}
				}
				errors.sample(channel.min(2), dst[y * dst_stride + x * channels + channel], sum);
			}
		}
	}
}

/// Enlarging, reducing a little or a lot, single axes, no change, and sides around the 16 and 32 of the vector blocks.
#[test]
fn planar_filters() {
	for filter in [Filter::Bilinear, Filter::CatmullRom] {
		let mut errors = Errors::default();
		for (input, output) in [
			(Size(2, 2), Size(14, 10)),
			(Size(26, 14), Size(26, 36)),
			(Size(38, 24), Size(14, 24)),
			(Size(26, 24), Size(6, 8)),
			(Size(52, 26), Size(44, 42)),
			(Size(66, 98), Size(34, 32)),
			(Size(18, 10), Size(2, 2)),
			(Size(320, 180), Size(64, 36)),
			(Size(22, 34), Size(22, 34)),
		] {
			let (Size(sw, sh), Size(dw, dh)) = (input, output);
			let half = |Size(w, h): Size| Size(w / 2, h / 2);
			let y = pixels((sw + 3) * sh - 3, 125);
			let uv = pixels((sw + 1) * sh / 2 - 1, 43);
			let every_other = |from: usize| -> Vec<u8> {
				uv.chunks(sw + 1)
					.flat_map(|row| row[from..sw].iter().step_by(2).copied())
					.collect()
			};
			let (u, v) = (every_other(0), every_other(1));
			let mut scaler = Scaler::new(input, output, filter).unwrap();

			let mut luma = vec![77; (dw + 3) * dh - 3];
			let mut chroma = vec![77; (dw + 5) * dh / 2 - 5];
			scaler
				.scale(
					Yuv::Nv12(Plane(&y, sw + 3), Plane(&uv, sw + 1)),
					Yuv::Nv12(Plane(&mut luma, dw + 3), Plane(&mut chroma, dw + 5)),
				)
				.unwrap();
			check_plane(&mut errors, (&y, input, sw + 3), (&luma, output, dw + 3), 1, filter);
			let halves = (half(input), half(output));
			check_plane(
				&mut errors,
				(&uv, halves.0, sw + 1),
				(&chroma, halves.1, dw + 5),
				2,
				filter,
			);

			// I420 has the same samples in other places.
			let mut same = vec![77; luma.len()];
			let mut a = vec![77; (dw / 2 + 1) * dh / 2 - 1];
			let mut b = a.clone();
			scaler
				.scale(
					Yuv::I420(Plane(&y, sw + 3), Plane(&u, sw / 2), Plane(&v, sw / 2)),
					Yuv::I420(
						Plane(&mut same, dw + 3),
						Plane(&mut a, dw / 2 + 1),
						Plane(&mut b, dw / 2 + 1),
					),
				)
				.unwrap();
			assert_eq!(same, luma);
			for plane in [&a, &b] {
				padding(plane, dw / 2, dw / 2 + 1);
			}
			for row in 0..dh / 2 {
				for x in 0..dw / 2 {
					let at = row * (dw / 2 + 1) + x;
					let pair = row * (dw + 5) + 2 * x;
					assert_eq!([a[at], b[at]], chroma[pair..pair + 2]);
				}
			}
		}
		errors.report(&format!("{filter:?} planar"));
	}
}

/// Packed pixels may have odd sides, and alpha is a channel like the others.
#[test]
fn packed_filters() {
	for filter in [Filter::Bilinear, Filter::CatmullRom] {
		let mut errors = Errors::default();
		for (input, output) in [
			(Size(1, 1), Size(3, 5)),
			(Size(31, 7), Size(1, 1)),
			(Size(47, 33), Size(17, 19)),
			(Size(133, 65), Size(37, 21)),
			(Size(16, 9), Size(33, 47)),
		] {
			let mut scaler = Scaler::new(input, output, filter).unwrap();
			for layout in [Packed::Rgb, Packed::Rgba, Packed::Bgra] {
				let channels = if layout == Packed::Rgb { 3 } else { 4 };
				let strides = (input.0 * channels + 5, output.0 * channels + 3);
				let src = pixels(strides.0 * input.1 - 5, 77 + input.0 as u32);
				let mut dst = vec![77; strides.1 * output.1 - 3];
				scaler
					.scale_packed(Plane(&src, strides.0), Plane(&mut dst, strides.1), layout)
					.unwrap();
				check_plane(
					&mut errors,
					(&src, input, strides.0),
					(&dst, output, strides.1),
					channels,
					filter,
				);
			}
		}
		errors.report(&format!("{filter:?} packed"));
	}
}

/// A pattern finer than the output can show has to come out as its mean, and not as whichever lines the centres hit.
#[test]
fn reduction_does_not_alias() {
	let (input, output) = (Size(192, 192), Size(64, 64));
	for filter in [Filter::Bilinear, Filter::CatmullRom] {
		let mut scaler = Scaler::new(input, output, filter).unwrap();
		for is_vertical in [false, true] {
			let src: Vec<u8> = (0..192 * 192)
				.map(|i| {
					if (if is_vertical { i / 192 } else { i % 192 }) % 3 == 1 {
						255
					} else {
						0
					}
				})
				.collect();
			let mut dst = vec![0; 64 * 64];
			let mut errors = Errors::default();
			let mut chroma = [vec![0; 32 * 32], vec![0; 32 * 32]];
			let [u, v] = &mut chroma;
			let grey = vec![128; 96 * 96];
			scaler
				.scale(
					Yuv::I420(Plane(&src, 192), Plane(&grey, 96), Plane(&grey, 96)),
					Yuv::I420(Plane(&mut dst, 64), Plane(u, 32), Plane(v, 32)),
				)
				.unwrap();
			check_plane(&mut errors, (&src, input, 192), (&dst, output, 64), 1, filter);
			assert!(chroma.concat().iter().all(|&x| x == 128));
			// The cut at the borders tips the balance there.
			for (at, &x) in dst.iter().enumerate() {
				let along = if is_vertical { at / 64 } else { at % 64 };
				assert!(
					!(2..62).contains(&along) || (84..=86).contains(&x),
					"{filter:?} left {x} at {at}"
				);
			}
		}
	}
}
