#![no_main]
#![forbid(unsafe_code)]
use kodecs_yuv::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
	let Some((&[w, h, s, t, m, p], bytes)) = data.split_first_chunk() else {
		return;
	};
	let size = Size(w.into(), h.into());
	let color = Color(
		[Matrix::Bt601, Matrix::Bt709, Matrix::Bt2020][m as usize % 3],
		if m & 4 == 0 { Range::Limited } else { Range::Full },
	);
	let layout = [Packed::Rgb, Packed::Rgba, Packed::Bgra][p as usize % 3];
	let stride = s as usize * 4;
	let mut out = vec![0; bytes.len()];
	let src = if p & 4 == 0 {
		Yuv::Yuyv(Plane(bytes, stride))
	} else {
		Yuv::Nv12(Plane(bytes, stride), Plane(bytes, t.into()))
	};
	let _ = to_rgb(size, src, Plane(&mut out, t as usize * 4), layout, color);
	let mut u = vec![0; bytes.len()];
	let mut v = u.clone();
	let dst = Yuv::I420(
		Plane(out.as_mut_slice(), t.into()),
		Plane(&mut u, t.into()),
		Plane(&mut v, t.into()),
	);
	let _ = from_rgb(size, Plane(bytes, stride), layout, dst, color);
	let _ = repack(
		size,
		src,
		Yuv::I420(
			Plane(&mut out, t.into()),
			Plane(&mut u, t.into()),
			Plane(&mut v, t.into()),
		),
	);
});
