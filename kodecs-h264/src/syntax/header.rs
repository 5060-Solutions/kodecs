//! The bit reader for slice headers, which takes them from the start of a NAL unit without
//! unescaping the slice data that follows.

#[cfg(verus_keep_ghost)]
use vstd::prelude::*;
#[cfg(verus_keep_ghost)]
use vstd::std_specs::bits::{axiom_u8_trailing_zeros, axiom_u64_leading_zeros};

use super::bits::Error;

/// Reads bits from the start of a slice's payload, removing emulation prevention (7.4.1) as it
/// loads each byte.
///
/// It allocates nothing and loads at most a few bytes past the last bit read. A byte sequence
/// 7.4.1 forbids is an error only once a read needs the bits after it.
#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeaderReader<'a> {
	/// The payload through the byte that holds the stop bit.
	data: &'a [u8],
	/// Whether `data` still holds emulation prevention bytes.
	escaped: bool,
	/// The next byte of `data` to load.
	at: usize,
	/// Zero bytes just loaded, up to two. Only counted when `escaped`.
	zeros: u8,
	/// The loaded bits not yet read, from the most significant bit down, then zeros.
	cache: u64,
	/// How many bits `cache` holds.
	bits: u32,
	/// RBSP bits loaded so far, read or not.
	loaded: usize,
}

#[cfg(verus_keep_ghost)]
verus! {
impl<'a> HeaderReader<'a> {
	/// The reader's invariant: it never points past its data, whose last byte holds the stop bit.
	pub closed spec fn wf(&self) -> bool {
		&&& 0 < self.data.len() <= usize::MAX / 8
		&&& self.data@[self.data.len() - 1] != 0
		&&& self.at <= self.data.len()
		&&& self.zeros <= 2
		&&& self.bits <= 64
		&&& self.bits <= self.loaded <= self.at * 8
	}
}
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
impl<'a> HeaderReader<'a> {
	/// Reads a NAL unit's payload, with its emulation prevention bytes.
	#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r matches Ok(reader) ==> reader.wf(),))]
	pub fn ebsp(payload: &'a [u8]) -> Result<Self, Error> {
		Self::new(payload, true)
	}

	/// Reads a payload whose emulation prevention bytes are already removed.
	#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r matches Ok(reader) ==> reader.wf(),))]
	pub fn rbsp(rbsp: &'a [u8]) -> Result<Self, Error> {
		Self::new(rbsp, false)
	}

	/// Finds the stop bit, refusing a payload without one. A slice's may be followed by
	/// `cabac_zero_word`s (7.3.2.10), escaped as 0x000003.
	#[cfg_attr(verus_keep_ghost, verus_spec(r => ensures r matches Ok(reader) ==> reader.wf(),))]
	fn new(data: &'a [u8], escaped: bool) -> Result<Self, Error> {
		if data.len() > usize::MAX / 8 {
			return Err(Error::Range);
		}
		let mut n = data.len();
		#[cfg_attr(verus_keep_ghost, verus_spec(
			invariant
				n <= data.len(),
			ensures
				n > 0 ==> data@[n - 1] != 0,
			decreases n,
		))]
		while n > 0 {
			let emulation = escaped && n >= 3 && data[n - 1] == 3 && data[n - 2] == 0 && data[n - 3] == 0;
			if data[n - 1] != 0 && !emulation {
				break;
			}
			n -= 1;
		}
		if n == 0 {
			return Err(Error::NoStopBit);
		}
		Ok(Self {
			data: &data[..n],
			escaped,
			at: 0,
			zeros: 0,
			cache: 0,
			bits: 0,
			loaded: 0,
		})
	}

	/// Loads bytes until `cache` holds over 56 bits, or the stop bit or a sequence 7.4.1 forbids
	/// comes next.
	#[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf(), ensures final(self).wf(),))]
	fn refill(&mut self) {
		#[cfg_attr(verus_keep_ghost, verus_spec(
			invariant
				self.wf(),
			decreases self.data.len() - self.at,
		))]
		while self.bits <= 56 && self.at < self.data.len() {
			let byte = self.data[self.at];
			if self.escaped {
				if self.zeros == 2 && byte <= 3 {
					if byte < 3 || (self.at + 1 < self.data.len() && self.data[self.at + 1] > 3) {
						return;
					}
					self.zeros = 0;
					self.at += 1;
					continue;
				}
				self.zeros = if byte == 0 { self.zeros + 1 } else { 0 };
			}
			self.at += 1;
			let (kept, count) = if self.at == self.data.len() {
				proof! {
					axiom_u8_trailing_zeros(byte);
				}
				// Clears the stop bit, below which there are only zeros.
				(byte & (byte - 1), 7 - byte.trailing_zeros())
			} else {
				(byte, 8)
			};
			self.cache |= (kept as u64) << (56 - self.bits);
			self.bits += count;
			self.loaded += count as usize;
		}
	}

	/// Why a read needs more bits than `refill` could load.
	#[cfg_attr(verus_keep_ghost, verus_spec(requires self.wf(),))]
	fn short(&self) -> Error {
		if self.at < self.data.len() {
			Error::Range
		} else {
			Error::Eof
		}
	}

	/// Whether slice data follows, before the stop bit.
	#[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf(), ensures final(self).wf(),))]
	pub fn more_data(&mut self) -> bool {
		self.refill();
		self.bits > 0 || self.at < self.data.len()
	}

	/// Number of RBSP bits read.
	#[cfg_attr(verus_keep_ghost, verus_spec(requires self.wf(),))]
	pub fn position(&self) -> usize {
		self.loaded - self.bits as usize
	}

	/// Reads `u(n)`, an unsigned integer of up to 32 bits, most significant bit first.
	#[cfg_attr(verus_keep_ghost, verus_spec(r =>
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			r matches Ok(v) ==> n < 32 ==> v < (1u32 << n),
	))]
	pub fn read_bits(&mut self, n: u32) -> Result<u32, Error> {
		if n > 32 {
			return Err(Error::Range);
		}
		if n > self.bits {
			self.refill();
			if n > self.bits {
				return Err(self.short());
			}
		}
		// Two shifts, as `n` may be 0.
		let v = (self.cache >> 1) >> (63 - n);
		proof! {
			let cache = self.cache;
			assert(n < 32 ==> (((cache >> 1) >> sub(63, n as u64)) as u32) < (1u32 << n)) by (bit_vector);
		}
		self.cache <<= n;
		self.bits -= n;
		Ok(v as u32)
	}

	/// Reads a flag, `u(1)`.
	#[cfg_attr(verus_keep_ghost, verus_spec(requires old(self).wf(), ensures final(self).wf(),))]
	pub fn flag(&mut self) -> Result<bool, Error> {
		Ok(self.read_bits(1)? != 0)
	}

	/// Reads `ue(v)`, an unsigned Exp-Golomb code, up to the 32-bit range (9.1).
	#[cfg_attr(verus_keep_ghost, verus_spec(r =>
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			r matches Ok(v) ==> v < u32::MAX,
	))]
	pub fn read_ue(&mut self) -> Result<u32, Error> {
		if self.bits < 32 {
			self.refill();
		}
		let zeros = self.cache.leading_zeros();
		if zeros >= 32 && self.bits >= 32 {
			return Err(Error::Golomb);
		}
		if zeros >= self.bits {
			return Err(self.short());
		}
		proof! {
			axiom_u64_leading_zeros(self.cache);
			assert(1u32 <= (1u32 << zeros) <= 0x8000_0000) by (bit_vector)
				requires zeros < 32;
		}
		// The zeros and the one after them, then as many bits again.
		self.read_bits(zeros + 1)?;
		let suffix = self.read_bits(zeros)?;
		Ok((1u32 << zeros) - 1 + suffix)
	}

	/// Reads `ue(v)`, refusing a value over `max`.
	#[cfg_attr(verus_keep_ghost, verus_spec(r =>
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			r matches Ok(v) ==> v <= max,
	))]
	pub fn read_ue_max(&mut self, max: u32) -> Result<u32, Error> {
		let v = self.read_ue()?;
		if v > max {
			return Err(Error::Range);
		}
		Ok(v)
	}

	/// Reads `se(v)`, a signed Exp-Golomb code (9.1.1).
	#[cfg_attr(verus_keep_ghost, verus_spec(r =>
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			r matches Ok(v) ==> v > i32::MIN,
	))]
	pub fn read_se(&mut self) -> Result<i32, Error> {
		let k = self.read_ue()?;
		// 1, 2, 3, 4, ... map to 1, -1, 2, -2, ...
		let magnitude = (k / 2 + k % 2) as i32;
		Ok(if k % 2 == 1 { magnitude } else { -magnitude })
	}

	/// Reads `se(v)`, refusing a value outside `min..=max`.
	#[cfg_attr(verus_keep_ghost, verus_spec(r =>
		requires
			old(self).wf(),
		ensures
			final(self).wf(),
			r matches Ok(v) ==> min <= v <= max,
	))]
	pub fn read_se_bounded(&mut self, min: i32, max: i32) -> Result<i32, Error> {
		let v = self.read_se()?;
		if v < min || v > max {
			return Err(Error::Range);
		}
		Ok(v)
	}
}

#[cfg(test)]
mod test;
