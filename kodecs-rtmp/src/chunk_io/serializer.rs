use super::chunk_header::{ChunkHeader, ChunkHeaderFormat};
use crate::chunk_io::ChunkSerializationError;
use crate::messages::{MessagePayload, RtmpMessage};
use crate::time::RtmpTimestamp;
use bytes::BufMut;

const INITIAL_MAX_CHUNK_SIZE: u32 = 128;
const MAX_INITIAL_TIMESTAMP: u32 = 16777215;
const MAX_MESSAGE_LENGTH: usize = 16777215;
/// Outbound messages use chunk stream IDs `FIRST_CSID..FIRST_CSID + CSIDS`.
const FIRST_CSID: u8 = 2;
const CSIDS: usize = 5;
/// A one-byte basic header, an 11-byte type 0 header, and an extended timestamp.
const MAX_HEADER_LENGTH: usize = 16;
/// A type 3 continuation's basic header and extended timestamp.
const MAX_CONTINUATION_HEADER_LENGTH: usize = 5;

/// One initial header and a type 3 header reused between payload chunks.
/// The chunk size is the one in effect when the message was queued.
pub(crate) struct Headers {
	first: [u8; MAX_HEADER_LENGTH],
	continuation: [u8; MAX_CONTINUATION_HEADER_LENGTH],
	first_len: u8,
	continuation_len: u8,
	chunk_size: usize,
	pub(crate) wire_len: usize,
}

impl Headers {
	fn first(&self) -> &[u8] {
		&self.first[..self.first_len as usize]
	}

	fn continuation(&self) -> &[u8] {
		&self.continuation[..self.continuation_len as usize]
	}

	/// Seek directly to the next nonempty slice, including after a short write.
	/// After the first header the wire repeats (payload chunk, continuation),
	/// ending with a possibly short payload and no trailing continuation.
	pub(crate) fn slice<'a>(&'a self, data: &'a [u8], offset: usize) -> &'a [u8] {
		debug_assert!(offset < self.wire_len);
		let Some(offset) = offset.checked_sub(self.first().len()) else {
			return &self.first()[offset..];
		};
		let stride = self.chunk_size + self.continuation().len();
		let within = offset % stride;
		if within >= self.chunk_size {
			return &self.continuation()[within - self.chunk_size..];
		}
		let start = offset / stride * self.chunk_size;
		&data[start + within..data.len().min(start + self.chunk_size)]
	}
}

/// Allows serializing RTMP messages into RTMP chunks.
///
/// Due to the nature of the RTMP chunking protocol, the same serializer should be used
/// for all messages that need to be sent to the same peer.
pub(crate) struct ChunkSerializer {
	previous_headers: [Option<ChunkHeader>; CSIDS],
	previous_formats: [Option<ChunkHeaderFormat>; CSIDS],
	max_chunk_size: u32,
}

impl Default for ChunkSerializer {
	fn default() -> Self {
		Self::new()
	}
}

impl ChunkSerializer {
	/// Creates a new `ChunkSerializer`.
	///
	/// By default (per the RTMP specification) the serializer will break any message into RTMP
	/// chunks with a max size of 128.  To change this amount a call to `set_max_chunk_size()` is
	/// required.
	pub(crate) fn new() -> ChunkSerializer {
		ChunkSerializer {
			max_chunk_size: INITIAL_MAX_CHUNK_SIZE,
			previous_headers: Default::default(),
			previous_formats: Default::default(),
		}
	}

	/// Changes the maximum amount of bytes from RTMP messages that can be in a single RTMP chunk.
	///
	/// Changing the maximum chunk size requires notifying the receiver of the change, as it will
	/// affect every chunk you send out from here on out.  Therefore, when this method is called
	/// we automatically serialize a `SetChunkSize` RTMP message to be sent to the peer.  This
	/// packet *must* be sent and cannot be ignored.
	pub(crate) fn set_max_chunk_size(
		&mut self,
		new_size: u32,
		time: RtmpTimestamp,
	) -> Result<Vec<u8>, ChunkSerializationError> {
		// Zero would never advance through a payload, splitting it into empty chunks forever.
		if !(1..=super::MAX_CHUNK_SIZE).contains(&new_size) {
			return Err(ChunkSerializationError::InvalidMaxChunkSize {
				attempted_chunk_size: new_size,
			});
		}

		let set_chunk_size_message = RtmpMessage::SetChunkSize { size: new_size };
		let message_payload = MessagePayload::from_rtmp_message(set_chunk_size_message, time, 0)?;
		let packet = self.serialize(&message_payload, true)?;

		self.max_chunk_size = new_size;
		Ok(packet)
	}

	/// Serializes a message into one or more RTMP chunks.
	///
	/// The first chunk can reuse header fields from the preceding message on its chunk
	/// stream. Set `force_uncompressed` for peers that require a full type 0 header.
	/// Continuation chunks always use type 3.
	pub(crate) fn serialize(
		&mut self,
		message: &MessagePayload,
		force_uncompressed: bool,
	) -> Result<Vec<u8>, ChunkSerializationError> {
		let headers = self.headers(message, force_uncompressed)?;
		let mut bytes = Vec::with_capacity(headers.wire_len);
		bytes.extend_from_slice(headers.first());
		for (index, chunk) in message.data.chunks(headers.chunk_size).enumerate() {
			if index != 0 {
				bytes.extend_from_slice(headers.continuation());
			}
			bytes.extend_from_slice(chunk);
		}
		debug_assert_eq!(bytes.len(), headers.wire_len);
		Ok(bytes)
	}

	/// Prepare all headers without copying the payload. Failure leaves history unchanged.
	pub(crate) fn headers(
		&mut self,
		message: &MessagePayload,
		force_uncompressed: bool,
	) -> Result<Headers, ChunkSerializationError> {
		let size = message.data.len();
		if size > MAX_MESSAGE_LENGTH {
			return Err(ChunkSerializationError::MessageTooLong { size });
		}
		let csid = get_csid_for_message_type(message.type_id);
		let mut first = [0; MAX_HEADER_LENGTH];
		let mut dst = &mut first[..];
		let (header, format) = self.write_first_header(&mut dst, csid, force_uncompressed, message);
		let first_len = MAX_HEADER_LENGTH - dst.len();

		let mut continuation = [0; MAX_CONTINUATION_HEADER_LENGTH];
		continuation[0] = ((ChunkHeaderFormat::Empty as u8) << 6) | csid;
		let continuation_len = if header.timestamp_field >= MAX_INITIAL_TIMESTAMP {
			continuation[1..].copy_from_slice(&header.timestamp_field.to_be_bytes());
			MAX_CONTINUATION_HEADER_LENGTH
		} else {
			1
		};
		let index = usize::from(csid - FIRST_CSID);
		self.previous_headers[index] = Some(header);
		self.previous_formats[index] = Some(format);

		let chunk_size = self.max_chunk_size as usize;
		let continuations = size.saturating_sub(1) / chunk_size;
		Ok(Headers {
			first,
			continuation,
			first_len: first_len as u8,
			continuation_len: continuation_len as u8,
			chunk_size,
			wire_len: first_len + size + continuations * continuation_len,
		})
	}

	/// Writes the header of a message's first chunk, compressed against the previous message
	/// on its chunk stream, and returns it for the continuations and the next message.
	fn write_first_header(
		&self,
		bytes: &mut impl BufMut,
		csid: u8,
		force_uncompressed: bool,
		message: &MessagePayload,
	) -> (ChunkHeader, ChunkHeaderFormat) {
		let mut header = ChunkHeader {
			timestamp: message.timestamp,
			timestamp_field: message.timestamp.value,
			message_type_id: message.type_id,
			message_stream_id: message.message_stream_id,
			message_length: message.data.len() as u32,
		};

		let index = usize::from(csid - FIRST_CSID);
		let previous = &self.previous_headers[index];
		let header_format = match previous {
			Some(previous) if !force_uncompressed => {
				let delta = (header.timestamp - previous.timestamp).value;
				let mut format = if header.timestamp.value < previous.timestamp.value || delta >= 1 << 31 {
					ChunkHeaderFormat::Full
				} else {
					get_header_format(&header, delta, previous)
				};
				if self.previous_formats[index] == Some(ChunkHeaderFormat::Full)
					&& delta != 0 && format == ChunkHeaderFormat::Empty
				{
					format = ChunkHeaderFormat::TimeDeltaOnly;
				}
				if format != ChunkHeaderFormat::Full {
					header.timestamp_field = delta;
				}
				format
			}
			_ => ChunkHeaderFormat::Full,
		};

		// Our outbound CSIDs (2 through 6) fit in a one-byte basic header.
		bytes.put_u8(((header_format as u8) << 6) | csid);
		if header_format != ChunkHeaderFormat::Empty {
			let timestamp = header.timestamp_field.min(MAX_INITIAL_TIMESTAMP);
			bytes.put_slice(&timestamp.to_be_bytes()[1..]);
		}
		if matches!(
			header_format,
			ChunkHeaderFormat::Full | ChunkHeaderFormat::TimeDeltaWithoutMessageStreamId
		) {
			bytes.put_slice(&header.message_length.to_be_bytes()[1..]);
			bytes.put_u8(header.message_type_id);
		}
		if header_format == ChunkHeaderFormat::Full {
			bytes.put_slice(&header.message_stream_id.to_le_bytes());
		}
		if header.timestamp_field >= MAX_INITIAL_TIMESTAMP {
			bytes.put_slice(&header.timestamp_field.to_be_bytes());
		}
		(header, header_format)
	}
}

fn get_csid_for_message_type(message_type_id: u8) -> u8 {
	// Naive resolution, purpose (afaik) is to allow repeated messages
	// to utilize header compression by spreading them across chunk streams
	match message_type_id {
		1..=6 => 2,
		18 | 19 => 3,
		9 => 4,
		8 => 5,
		_ => 6,
	}
}

fn get_header_format(current_header: &ChunkHeader, delta: u32, previous_header: &ChunkHeader) -> ChunkHeaderFormat {
	if current_header.message_stream_id != previous_header.message_stream_id {
		return ChunkHeaderFormat::Full;
	}

	if current_header.message_type_id != previous_header.message_type_id
		|| current_header.message_length != previous_header.message_length
	{
		return ChunkHeaderFormat::TimeDeltaWithoutMessageStreamId;
	}

	if delta != previous_header.timestamp_field {
		return ChunkHeaderFormat::TimeDeltaOnly;
	}

	ChunkHeaderFormat::Empty
}

#[cfg(test)]
mod test;
