use crate::{Error, Packed, Plane, Size, Yuv, api};

/// Pixel-centred convolution. The footprint grows with the reduction, so that no source sample is skipped, and is cut off at
/// the borders.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Filter {
	/// A triangle that reaches one sample, or one output pixel if that is larger.
	Bilinear,
	/// Keys' cubic with a = -1/2, which is sharper and reaches twice as far.
	CatmullRom,
}

/// For each output sample along an axis, the first source sample and the weights of `taps` from there on.
#[derive(Clone, Debug)]
struct Axis {
	taps: usize,
	starts: Vec<u32>,
	weights: Vec<i16>,
}

impl Axis {
	fn new(src: usize, dst: usize, filter: Filter) -> Self {
		let is_cubic = filter == Filter::CatmullRom;
		let taps = api::count_taps(src, dst, is_cubic);
		let (mut starts, mut weights) = (vec![0; dst], vec![0; dst * taps]);
		api::weigh(src, dst, is_cubic, taps, &mut starts, &mut weights);
		Self { taps, starts, weights }
	}
}

/// Rows in each step of both passes.
const ROWS: usize = 16;

#[derive(Clone, Debug, Default)]
struct Scratch {
	/// Sixteen rows after the vertical pass, and the same on their side.
	band: Vec<i16>,
	on_side: Vec<i16>,
	rows: Vec<u8>,
}

#[derive(Clone, Debug)]
struct Resample {
	src: Size,
	dst: Size,
	x: Axis,
	y: Axis,
}

impl Resample {
	fn new(src: Size, dst: Size, filter: Filter) -> Self {
		Self {
			src,
			dst,
			x: Axis::new(src.0, dst.0, filter),
			y: Axis::new(src.1, dst.1, filter),
		}
	}

	fn run(&self, src: Plane<&[u8]>, dst: Plane<&mut [u8]>, channels: usize, scratch: &mut Scratch) {
		let (width, out) = (self.src.0 * channels, self.dst.0 * channels);
		let (columns, room) = (width.next_multiple_of(32), out.next_multiple_of(ROWS));
		// These only grow, so a scaler allocates nothing once it has done each kind of image.
		let grow = |len: usize, need: usize| len.max(need);
		scratch.band.resize(grow(scratch.band.len(), ROWS * columns), 0);
		scratch.on_side.resize(grow(scratch.on_side.len(), ROWS * columns), 0);
		scratch.rows.resize(grow(scratch.rows.len(), ROWS * room), 0);
		let band = &mut scratch.band[..ROWS * columns];
		let on_side = &mut scratch.on_side[..ROWS * columns];
		let rows = &mut scratch.rows[..ROWS * room];
		let steps = self
			.y
			.starts
			.chunks(ROWS)
			.zip(self.y.weights.chunks(ROWS * self.y.taps));
		let mut dst_rows = dst.0.chunks_mut(dst.1);
		for (starts, weights) in steps {
			api::vertical(src.0, src.1, width, starts, weights, self.y.taps, columns, band);
			api::horizontal(
				band,
				on_side,
				columns,
				channels,
				&self.x.starts,
				&self.x.weights,
				self.x.taps,
				room,
				rows,
			);
			for (to, from) in dst_rows.by_ref().zip(rows.chunks_exact(room)).take(starts.len()) {
				to[..out].copy_from_slice(&from[..out]);
			}
		}
	}
}

/// Resizes images from one size to another. It keeps its weights and scratch, so use one again for each frame of a stream.
#[derive(Clone, Debug)]
pub struct Scaler {
	full: Resample,
	/// The chroma planes of 4:2:0, unless a dimension is odd.
	half: Option<Resample>,
	scratch: Scratch,
}

impl Scaler {
	/// Compute the weights. No side may be zero or above 2^24.
	pub fn new(src: Size, dst: Size, filter: Filter) -> Result<Self, Error> {
		if [src.0, src.1, dst.0, dst.1].iter().any(|n| !(1..=1 << 24).contains(n)) {
			return Err(Error::Dimensions);
		}
		let half = |Size(w, h): Size| Size(w / 2, h / 2);
		let is_even = src.check(true).and(dst.check(true)).is_ok();
		Ok(Self {
			full: Resample::new(src, dst, filter),
			half: is_even.then(|| Resample::new(half(src), half(dst), filter)),
			scratch: Scratch::default(),
		})
	}

	/// Resize I420 to I420 or NV12 to NV12.
	pub fn scale(&mut self, src: Yuv<&[u8]>, dst: Yuv<&mut [u8]>) -> Result<(), Error> {
		let (full, scratch) = (&self.full, &mut self.scratch);
		let half = self.half.as_ref().ok_or(Error::Dimensions)?;
		src.check(full.src)?;
		dst.check(full.dst)?;
		match (src, dst) {
			(Yuv::I420(y, u, v), Yuv::I420(a, b, c)) => {
				full.run(y, a, 1, scratch);
				half.run(u, b, 1, scratch);
				half.run(v, c, 1, scratch);
			}
			(Yuv::Nv12(y, uv), Yuv::Nv12(a, b)) => {
				full.run(y, a, 1, scratch);
				half.run(uv, b, 2, scratch);
			}
			_ => return Err(Error::Format),
		}
		Ok(())
	}

	/// Resize packed pixels of any dimensions. Each channel is filtered by itself, so colour behind partly transparent alpha
	/// has to be premultiplied.
	pub fn scale_packed(&mut self, src: Plane<&[u8]>, dst: Plane<&mut [u8]>, layout: Packed) -> Result<(), Error> {
		src.check(self.full.src, layout.bytes())?;
		dst.check(self.full.dst, layout.bytes())?;
		self.full.run(src, dst, layout.bytes(), &mut self.scratch);
		Ok(())
	}
}
