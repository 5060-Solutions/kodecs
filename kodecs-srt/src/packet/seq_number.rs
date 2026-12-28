use super::modular_num::modular_num;

modular_num! {
	pub SeqNumber(u32, 31)
}

impl SeqNumber {
	#[cfg(test)]
	pub(crate) const MAX_DIFF: u32 = Self::MAX / 2;

	#[must_use]
	pub(crate) fn increment(&mut self) -> Self {
		let next = *self;
		*self += 1;
		next
	}
}
