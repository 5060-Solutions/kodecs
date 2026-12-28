pub(crate) use crate::api::Checkpoint;
use crate::{Error, api::EncodeError};
use std::ops::Range;

/// Own the exclusive frame borrow across range coding and SILK/CELT trials.
pub(crate) struct Encoder<'a> {
	buf: &'a mut [u8],
	state: Checkpoint,
}

impl<'a> Encoder<'a> {
	pub(crate) fn new(buf: &'a mut [u8]) -> Self {
		Self {
			state: Checkpoint::new(buf.len()),
			buf,
		}
	}
	/// The coder and the buffer that it writes to.
	pub(in crate::safe) fn parts(&mut self) -> (&mut Checkpoint, &mut [u8]) {
		(&mut self.state, self.buf)
	}
	pub(crate) fn encode(&mut self, bounds: Range<u32>, total: u32) {
		self.state.encode(self.buf, bounds.start, bounds.end, total);
	}
	pub(crate) fn encode_bin(&mut self, bounds: Range<u32>, bits: u32) {
		self.state.encode_bin(self.buf, bounds.start, bounds.end, bits);
	}
	pub(crate) fn bit_logp(&mut self, bit: bool, logp: u32) {
		self.state.bit_logp(self.buf, bit, logp);
	}
	pub(crate) fn icdf(&mut self, index: usize, table: &[u8], bits: u32) {
		self.state.icdf(self.buf, index, table, bits);
	}
	pub(crate) fn uint(&mut self, value: u32, total: u32) {
		self.state.uint(self.buf, value, total);
	}
	pub(crate) fn bits(&mut self, value: u32, count: u32) {
		self.state.bits(self.buf, value, count);
	}
	pub(crate) fn shrink(&mut self, len: usize) {
		assert!(self.state.shrink(self.buf, len), "the frame size is within the buffer");
		self.buf = &mut std::mem::take(&mut self.buf)[..len];
	}
	pub(crate) fn skip_to_end(&mut self) {
		self.state.skip_to_end(self.buf.len());
	}
	pub(crate) fn len(&self) -> usize {
		self.buf.len()
	}
	pub(crate) fn range_bytes(&self) -> usize {
		self.state.front()
	}
	pub(crate) fn checkpoint(&self) -> Checkpoint {
		self.state
	}
	pub(crate) fn restore(&mut self, checkpoint: &Checkpoint) {
		assert!(checkpoint.back() <= self.buf.len());
		self.state = *checkpoint;
	}
	pub(crate) fn range(&self) -> u32 {
		self.state.range()
	}
	pub(crate) fn tell(&self) -> u32 {
		self.state.tell()
	}
	pub(crate) fn tell_frac(&self) -> u32 {
		self.state.tell_frac()
	}
	pub(crate) fn range_written(&self) -> &[u8] {
		&self.buf[..self.range_bytes()]
	}
	pub(crate) fn range_written_mut(&mut self) -> &mut [u8] {
		let n = self.range_bytes();
		&mut self.buf[..n]
	}
	pub(crate) fn raw_written(&self) -> &[u8] {
		&self.buf[self.state.back()..]
	}
	pub(crate) fn raw_written_mut(&mut self) -> &mut [u8] {
		let at = self.state.back();
		&mut self.buf[at..]
	}
	pub(crate) fn finish(mut self) -> Result<&'a mut [u8], Error> {
		self.state.finish(self.buf).map_err(|error| match error {
			EncodeError::BufferTooSmall => Error::BufferTooSmall,
			EncodeError::InvalidState => Error::InvalidState,
		})?;
		Ok(self.buf)
	}
}
