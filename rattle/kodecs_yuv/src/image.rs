use crate::api;
use core::fmt;

/// Visible dimensions in luma pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Size(pub usize, pub usize);

/// One plane. The distance between consecutive row starts is in bytes.
#[derive(Clone, Copy, Debug)]
pub struct Plane<B>(pub B, pub usize);

/// Plane order follows the name of the pixel format.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Yuv<B> {
	I420(Plane<B>, Plane<B>, Plane<B>),
	Nv12(Plane<B>, Plane<B>),
	Yuyv(Plane<B>),
}

/// RGB byte order. Alpha is ignored on input and set to 255 on output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Packed {
	Rgba,
	Bgra,
	Rgb,
}

/// Coefficients for gamma-encoded RGB. BT.2020 uses non-constant luminance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Matrix {
	Bt601,
	Bt709,
	Bt2020,
}

/// Limited uses Y 16..235 and Cb/Cr 16..240. Full uses 0..255.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Range {
	Limited,
	Full,
}

/// Matrix and quantization range for a conversion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Color(pub Matrix, pub Range);

/// An invalid layout. No destination plane is written on error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum Error {
	Dimensions,
	Stride,
	Buffer,
	Format,
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self {
			Self::Dimensions => "invalid or unrepresentable subsampled dimensions",
			Self::Stride => "row stride is smaller than the visible width",
			Self::Buffer => "plane ends before the last visible sample",
			Self::Format => "unsupported layout pair",
		})
	}
}
impl std::error::Error for Error {}

impl Size {
	pub(crate) fn check(self, planar: bool) -> Result<(), Error> {
		if self.0 == 0 || self.1 == 0 || !self.0.is_multiple_of(2) || (planar && !self.1.is_multiple_of(2)) {
			return Err(Error::Dimensions);
		}
		Ok(())
	}
}

impl<B: AsRef<[u8]>> Plane<B> {
	pub(crate) fn check(&self, Size(w, h): Size, bytes: usize) -> Result<(), Error> {
		let width = w.checked_mul(bytes).ok_or(Error::Dimensions)?;
		if self.1 < width {
			return Err(Error::Stride);
		}
		if (h - 1)
			.checked_mul(self.1)
			.and_then(|n| n.checked_add(width))
			.is_none_or(|n| n > self.0.as_ref().len())
		{
			return Err(Error::Buffer);
		}
		Ok(())
	}
}

impl<B: AsRef<[u8]>> Yuv<B> {
	pub(crate) fn check(&self, size: Size) -> Result<(), Error> {
		size.check(!matches!(self, Self::Yuyv(_)))?;
		let half = Size(size.0 / 2, size.1 / 2);
		match self {
			Self::I420(y, u, v) => {
				y.check(size, 1)?;
				u.check(half, 1)?;
				v.check(half, 1)
			}
			Self::Nv12(y, uv) => {
				y.check(size, 1)?;
				uv.check(half, 2)
			}
			Self::Yuyv(p) => p.check(size, 2),
		}
	}
}

impl<'a> Plane<&'a [u8]> {
	pub(crate) fn row(&self, y: usize, width: usize) -> &'a [u8] {
		&self.0[y * self.1..][..width]
	}
}

impl Plane<&mut [u8]> {
	/// Rows `y` and `y + 1`.
	fn pair(&mut self, y: usize, width: usize) -> (&mut [u8], &mut [u8]) {
		let (top, bottom) = self.0[y * self.1..].split_at_mut(self.1);
		(&mut top[..width], &mut bottom[..width])
	}

	fn row_mut(&mut self, y: usize, width: usize) -> &mut [u8] {
		&mut self.0[y * self.1..][..width]
	}
}

/// The rows of a YUV image that share a row of chroma, empty where the format has none.
struct Rows<B>(B, B, B, B);

impl<'a> Yuv<&'a [u8]> {
	fn rows(&self, y: usize, width: usize) -> Rows<&'a [u8]> {
		match self {
			Self::I420(p, u, v) => Rows(
				p.row(y, width),
				p.row(y + 1, width),
				u.row(y / 2, width / 2),
				v.row(y / 2, width / 2),
			),
			Self::Nv12(p, uv) => Rows(p.row(y, width), p.row(y + 1, width), uv.row(y / 2, width), &[]),
			Self::Yuyv(p) => Rows(p.row(y, 2 * width), p.row(y + 1, 2 * width), &[], &[]),
		}
	}
}

impl Yuv<&mut [u8]> {
	fn rows_mut(&mut self, y: usize, width: usize) -> Rows<&mut [u8]> {
		match self {
			Self::I420(p, u, v) => {
				let (top, bottom) = p.pair(y, width);
				Rows(top, bottom, u.row_mut(y / 2, width / 2), v.row_mut(y / 2, width / 2))
			}
			Self::Nv12(p, uv) => {
				let (top, bottom) = p.pair(y, width);
				Rows(top, bottom, uv.row_mut(y / 2, width), &mut [])
			}
			Self::Yuyv(p) => Rows(p.row_mut(y, 2 * width), &mut [], &mut [], &mut []),
		}
	}
}

impl<B> Yuv<B> {
	/// As the kernels number them.
	fn format(&self) -> u8 {
		match self {
			Self::I420(..) => 0,
			Self::Nv12(..) => 1,
			Self::Yuyv(_) => 2,
		}
	}
}

impl Packed {
	pub(crate) fn bytes(self) -> usize {
		if self == Self::Rgb { 3 } else { 4 }
	}
}
impl Color {
	fn code(self) -> u8 {
		2 * self.0 as u8 + self.1 as u8
	}
}

/// Convert packed RGB to YUV. Average chroma over 2×2 pixels (2×1 for YUYV).
pub fn from_rgb(
	size: Size,
	src: Plane<&[u8]>,
	layout: Packed,
	mut dst: Yuv<&mut [u8]>,
	color: Color,
) -> Result<(), Error> {
	dst.check(size)?;
	let bytes = layout.bytes();
	src.check(size, bytes)?;
	let format = dst.format();
	let step = if format == 2 { 1 } else { 2 };
	for y in (0..size.1).step_by(step) {
		let top = src.row(y, size.0 * bytes);
		let bottom = src.row(y + step - 1, size.0 * bytes);
		let Rows(luma, below, u, v) = dst.rows_mut(y, size.0);
		api::encode(
			top,
			bottom,
			luma,
			below,
			u,
			v,
			bytes,
			layout == Packed::Bgra,
			format,
			color.code(),
		);
	}
	Ok(())
}

/// Convert YUV to packed RGB. Each chroma sample is shared by its luma block.
pub fn to_rgb(
	size: Size,
	src: Yuv<&[u8]>,
	mut dst: Plane<&mut [u8]>,
	layout: Packed,
	color: Color,
) -> Result<(), Error> {
	src.check(size)?;
	let bytes = layout.bytes();
	dst.check(size, bytes)?;
	let half = size.0 / 2;
	for y in 0..size.1 {
		let (luma, u, v): (_, _, &[u8]) = match src {
			Yuv::I420(p, u, v) => (p.row(y, size.0), u.row(y / 2, half), v.row(y / 2, half)),
			Yuv::Nv12(p, uv) => (p.row(y, size.0), uv.row(y / 2, size.0), &[]),
			Yuv::Yuyv(p) => (p.row(y, 2 * size.0), &[], &[]),
		};
		api::decode(
			luma,
			u,
			v,
			dst.row_mut(y, size.0 * bytes),
			bytes,
			layout == Packed::Bgra,
			src.format(),
			color.code(),
		);
	}
	Ok(())
}

/// Losslessly convert between I420 and NV12, or average each two rows of YUYV chroma to either.
pub fn repack(size: Size, src: Yuv<&[u8]>, mut dst: Yuv<&mut [u8]>) -> Result<(), Error> {
	src.check(size)?;
	dst.check(size)?;
	let (from, to) = (src.format(), dst.format());
	if from == to || to == 2 {
		return Err(Error::Format);
	}
	// 4:2:0 has checked that the height is even.
	for y in (0..size.1).step_by(2) {
		let Rows(luma, below, u, v) = src.rows(y, size.0);
		let Rows(to_luma, to_below, to_u, to_v) = dst.rows_mut(y, size.0);
		api::repack(luma, below, u, v, to_luma, to_below, to_u, to_v, from, to);
	}
	Ok(())
}
