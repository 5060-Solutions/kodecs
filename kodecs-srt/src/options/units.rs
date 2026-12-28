use std::{
	fmt,
	ops::{Add, Deref, Mul, Sub},
};

macro_rules! unit {
	($name:ident, $suffix:literal $(, $op:ident => $trait:ident)*) => {
		#[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
		pub(crate) struct $name(pub(crate) u64);

		impl Deref for $name {
			type Target = u64;
			fn deref(&self) -> &Self::Target { &self.0 }
		}
		impl From<$name> for u64 { fn from(value: $name) -> Self { value.0 } }
		impl fmt::Display for $name {
			fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{} {}", self.0, $suffix) }
		}
		$(impl $trait for $name {
			type Output = Self;
			fn $op(self, rhs: Self) -> Self { Self(self.0.$op(rhs.0)) }
		})*
	};
}

unit!(ByteCount, "bytes", mul => Mul);

impl From<ByteCount> for usize {
	fn from(value: ByteCount) -> Self {
		value.0 as usize
	}
}

unit!(PacketSize, "bytes", add => Add, sub => Sub);

impl From<PacketSize> for usize {
	fn from(value: PacketSize) -> Self {
		value.0 as usize
	}
}

unit!(PacketCount, "packets");

impl From<PacketCount> for usize {
	fn from(value: PacketCount) -> Self {
		value.0 as usize
	}
}
