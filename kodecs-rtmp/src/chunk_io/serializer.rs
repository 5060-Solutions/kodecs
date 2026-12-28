use crate::api::{Encoder, Headers as WireHeaders};
use crate::chunk_io::ChunkSerializationError;
use crate::messages::MessagePayload;
use crate::time::RtmpTimestamp;

/// One initial header and a type 3 header reused between payload chunks.
/// The chunk size is the one in effect when the message was queued.
pub(crate) struct Headers {
	wire: WireHeaders,
	pub(crate) wire_len: usize,
}

impl Headers {
	fn new(wire: WireHeaders, size: usize) -> Self {
		let continuations = size.saturating_sub(1) / wire.size();
		let wire_len = wire.first().len() + size + continuations * wire.continuation().len();
		Self { wire, wire_len }
	}

	/// Seek directly to the next nonempty slice, including after a short write.
	/// After the first header the wire repeats (payload chunk, continuation),
	/// ending with a possibly short payload and no trailing continuation.
	pub(crate) fn slice<'a>(&'a self, data: &'a [u8], offset: usize) -> &'a [u8] {
		debug_assert!(offset < self.wire_len);
		let first = self.wire.first();
		let Some(offset) = offset.checked_sub(first.len()) else {
			return &first[offset..];
		};
		let (size, continuation) = (self.wire.size(), self.wire.continuation());
		let stride = size + continuation.len();
		let within = offset % stride;
		if within >= size {
			return &continuation[within - size..];
		}
		let start = offset / stride * size;
		&data[start + within..data.len().min(start + size)]
	}

	fn write(&self, data: &[u8]) -> Vec<u8> {
		let mut bytes = Vec::with_capacity(self.wire_len);
		bytes.extend_from_slice(self.wire.first());
		for (index, chunk) in data.chunks(self.wire.size()).enumerate() {
			if index != 0 {
				bytes.extend_from_slice(self.wire.continuation());
			}
			bytes.extend_from_slice(chunk);
		}
		debug_assert_eq!(bytes.len(), self.wire_len);
		bytes
	}
}

/// Keeps outbound header history for one connection.
pub(crate) struct ChunkSerializer(Encoder);

impl Default for ChunkSerializer {
	fn default() -> Self {
		Self::new()
	}
}

impl ChunkSerializer {
	pub(crate) fn new() -> Self {
		Self(Encoder::new())
	}

	/// Send the returned control message before any chunks of the new size.
	pub(crate) fn set_max_chunk_size(
		&mut self,
		new_size: u32,
		time: RtmpTimestamp,
	) -> Result<Vec<u8>, ChunkSerializationError> {
		let wire = self
			.0
			.set_max_chunk(new_size, time.value)
			.ok_or(ChunkSerializationError::InvalidMaxChunkSize {
				attempted_chunk_size: new_size,
			})?;
		let data = new_size.to_be_bytes();
		Ok(Headers::new(wire, data.len()).write(&data))
	}

	/// Set `force_uncompressed` for peers that require a full type 0 header.
	pub(crate) fn serialize(
		&mut self,
		message: &MessagePayload,
		force_uncompressed: bool,
	) -> Result<Vec<u8>, ChunkSerializationError> {
		Ok(self.headers(message, force_uncompressed)?.write(&message.data))
	}

	/// Prepare all headers without copying the payload. Failure leaves history unchanged.
	pub(crate) fn headers(
		&mut self,
		message: &MessagePayload,
		force_uncompressed: bool,
	) -> Result<Headers, ChunkSerializationError> {
		let size = message.data.len();
		let wire = self
			.0
			.encode(
				message.timestamp.value,
				message.type_id,
				message.message_stream_id,
				size,
				force_uncompressed,
			)
			.ok_or(ChunkSerializationError::MessageTooLong { size })?;
		Ok(Headers::new(wire, size))
	}
}

#[cfg(test)]
mod test;
