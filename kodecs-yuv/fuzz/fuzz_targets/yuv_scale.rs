#![no_main]
#![forbid(unsafe_code)]
use kodecs_yuv::*;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
	let Some((&[w, h, x, y, s, t, f], bytes)) = data.split_first_chunk() else {
		return;
	};
	let src = Yuv::Nv12(Plane(bytes, s.into()), Plane(bytes, t.into()));
	let mut a = vec![0; bytes.len()];
	let mut b = a.clone();
	let dst = Yuv::Nv12(Plane(a.as_mut_slice(), t.into()), Plane(&mut b, s.into()));
	let filter = if f & 1 == 0 {
		Filter::Bilinear
	} else {
		Filter::CatmullRom
	};
	let Ok(mut scaler) = Scaler::new(Size(w.into(), h.into()), Size(x.into(), y.into()), filter) else {
		return;
	};
	let _ = scaler.scale(src, dst);
	let layout = [Packed::Rgb, Packed::Rgba, Packed::Bgra][f as usize / 2 % 3];
	let (from, to) = (Plane(bytes, s as usize * 4), Plane(a.as_mut_slice(), t as usize * 4));
	let _ = scaler.scale_packed(from, to, layout);
});
