#![forbid(unsafe_code)]
#![cfg_attr(
	not(test),
	deny(
		clippy::unwrap_used,
		clippy::expect_used,
		clippy::panic,
		clippy::indexing_slicing,
		clippy::arithmetic_side_effects
	)
)]

use crate::api::Fault;

/// Framing or metadata error. No transport errors are involved.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
	/// The input ends inside a header or metadata field.
	Eof,
	/// An announced box body is incomplete.
	Truncated(FourCC),
	/// Invalid size, version, flags, field, or missing required box.
	Invalid(FourCC),
	/// Encoded size is not representable.
	TooLarge(FourCC),
	/// Insufficient space for a buffered metadata write.
	OutputOverflow,
}

/// Result of inspecting or encoding MP4 metadata.
pub type Result<T> = core::result::Result<T, Error>;

impl Error {
	pub(crate) fn fault(value: Fault) -> Self {
		match value {
			Fault::Truncated => Self::Eof,
			Fault::ShortBody(kind) => Self::Truncated(kind.into()),
			Fault::Invalid(kind) => Self::Invalid(kind.into()),
			Fault::TooLarge(kind) => Self::TooLarge(kind.into()),
		}
	}
}

impl core::fmt::Display for Error {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		match self {
			Self::Eof => f.write_str("truncated MP4 field"),
			Self::Truncated(k) => write!(f, "truncated MP4 box {k}"),
			Self::Invalid(k) => write!(f, "invalid or missing MP4 box {k}"),
			Self::TooLarge(k) => write!(f, "MP4 box {k} is too large"),
			Self::OutputOverflow => f.write_str("MP4 output length overflow"),
		}
	}
}
impl std::error::Error for Error {}

/// A four-byte ISO base media file format type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct FourCC(u32);

impl FourCC {
	/// Constructs a type from its bytes in file order.
	pub const fn new(bytes: [u8; 4]) -> Self {
		Self(u32::from_be_bytes(bytes))
	}

	/// Returns the bytes in file order.
	pub const fn as_bytes(self) -> [u8; 4] {
		self.0.to_be_bytes()
	}
}

impl From<u32> for FourCC {
	fn from(value: u32) -> Self {
		Self(value)
	}
}

impl From<FourCC> for u32 {
	fn from(value: FourCC) -> Self {
		value.0
	}
}

impl core::fmt::Display for FourCC {
	fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
		for byte in self.as_bytes() {
			let ch = if byte.is_ascii_graphic() {
				byte as char
			} else {
				'\u{FFFD}'
			};
			core::fmt::Write::write_char(f, ch)?;
		}
		Ok(())
	}
}
