use super::chunk_header::{ChunkHeader, ChunkHeaderFormat};
use crate::chunk_io::ChunkDeserializationError;
use crate::messages::MessagePayload;
use crate::time::RtmpTimestamp;
use bytes::{Buf, Bytes, BytesMut};
use std::collections::HashMap;
use std::mem;

const INITIAL_MAX_CHUNK_SIZE: usize = 128;
const MAX_INITIAL_TIMESTAMP: u32 = 0xff_ffff;
// The basic header has six bits for the common case. IDs 0 and 1 escape to longer forms.
const DIRECT: usize = 64;
// Allow control and media roles without letting every wire ID pin history.
const MAX_CHUNK_STREAMS: usize = 256;
// Four maximal 24-bit messages fit. Charge declared lengths before allocating.
const MAX_ASSEMBLY_BYTES: usize = 64 * 1024 * 1024;
const MAX_INPUT_BYTES: usize = 64 * 1024 * 1024;

/// Header history doubles as the metadata of any message in progress. Commit a
/// chunk only once its entire body is present, so a partial assembly is never empty.
struct CsidSlot {
	header: ChunkHeader,
	data: BytesMut,
}

struct Streams {
	direct: [Option<CsidSlot>; DIRECT],
	overflow: HashMap<u32, CsidSlot>,
	count: usize,
}

impl Streams {
	fn get_mut(&mut self, csid: u32) -> Option<&mut CsidSlot> {
		match self.direct.get_mut(csid as usize) {
			Some(slot) => slot.as_mut(),
			None => self.overflow.get_mut(&csid),
		}
	}

	fn slot(&mut self, csid: u32, format: ChunkHeaderFormat) -> Result<&mut CsidSlot, ChunkDeserializationError> {
		let mut new = || {
			if self.count == MAX_CHUNK_STREAMS {
				return Err(ChunkDeserializationError::ChunkStreamLimit);
			}
			if format != ChunkHeaderFormat::Full {
				return Err(ChunkDeserializationError::NoPreviousChunkOnStream { csid });
			}
			self.count += 1;
			Ok(CsidSlot {
				header: ChunkHeader::new(),
				data: BytesMut::new(),
			})
		};
		if let Some(slot) = self.direct.get_mut(csid as usize) {
			return match slot {
				Some(slot) => Ok(slot),
				None => Ok(slot.insert(new()?)),
			};
		}
		use std::collections::hash_map::Entry;
		match self.overflow.entry(csid) {
			Entry::Occupied(entry) => Ok(entry.into_mut()),
			Entry::Vacant(entry) => Ok(entry.insert(new()?)),
		}
	}

	/// Make room for declared lengths even when other streams borrowed
	/// oversized slabs. Only copy bytes that peers actually sent.
	fn trim(&mut self) {
		for slot in self.direct.iter_mut().flatten().chain(self.overflow.values_mut()) {
			let length = slot.header.message_length as usize;
			if slot.data.capacity() > length {
				// A slab grown from input is already more than half full. Give
				// it its exact charge so the next chunk cannot trigger another
				// growth and trim. A recycled slab may hold only one chunk.
				// In that case require twice as much input before growing again.
				let mut tight = BytesMut::with_capacity(length.min(2 * slot.data.len()));
				tight.extend_from_slice(&slot.data);
				slot.data = tight;
			}
		}
	}

	#[cfg(any(test, feature = "fuzz"))]
	fn slots(&self) -> impl Iterator<Item = &CsidSlot> {
		self.direct.iter().flatten().chain(self.overflow.values())
	}
}

/// Keep one released frame per power-of-two size class. The 24-bit message
/// length bounds the largest index at 24. Smaller frames cannot evict a
/// keyframe, and a slightly larger or smaller keyframe can reuse its storage.
#[derive(Default)]
struct Slabs {
	idle: Vec<Bytes>,
	/// Idle capacity plus the part of active slabs above their declared lengths.
	extra: usize,
}

impl Slabs {
	fn take(&mut self, length: usize) -> BytesMut {
		let size = length.next_power_of_two();
		let Some(idle) = self.idle.get_mut(size.ilog2() as usize).filter(|b| !b.is_empty()) else {
			return BytesMut::new();
		};
		self.extra -= size;
		// A caller or a downstream viewer may still hold the previous frame.
		let Ok(mut slab) = mem::take(idle).try_into_mut() else {
			return BytesMut::new();
		};
		debug_assert_eq!(slab.capacity(), size);
		self.extra += size - length;
		slab.clear();
		slab
	}

	fn finish(&mut self, data: BytesMut) -> Bytes {
		let size = data.capacity();
		self.extra -= size - data.len();
		let data = data.freeze();
		// At the memory limit we may have had room only for an exact fit.
		if size.is_power_of_two() {
			let index = size.ilog2() as usize;
			if self.idle.len() <= index {
				self.idle.resize_with(index + 1, Bytes::new);
			}
			if self.idle[index].is_empty() {
				self.extra += size;
			}
			self.idle[index] = data.clone();
		}
		data
	}
}

/// One connection's incoming chunk history and interleaved messages.
pub(crate) struct ChunkDeserializer {
	max_chunk_size: usize,
	buffer: BytesMut,
	/// Dropped on a fatal error. Keep the table off the stack as roles change hands.
	streams: Option<Box<Streams>>,
	assembly_bytes: usize,
	slabs: Slabs,
}

impl Default for ChunkDeserializer {
	fn default() -> Self {
		Self::new()
	}
}

impl ChunkDeserializer {
	pub(crate) fn new() -> Self {
		Self {
			max_chunk_size: INITIAL_MAX_CHUNK_SIZE,
			buffer: BytesMut::with_capacity(4096),
			streams: Some(Box::new(Streams {
				direct: [const { None }; DIRECT],
				overflow: HashMap::new(),
				count: 0,
			})),
			assembly_bytes: 0,
			slabs: Slabs::default(),
		}
	}

	/// Pass each byte once. After a message, apply any Set Chunk Size or Abort
	/// before draining buffered input with an empty slice. After None, supply more bytes.
	/// Single-chunk messages share the input buffer. Copy long-lived payloads
	/// (e.g. a cached keyframe) to release its backing storage.
	pub(crate) fn get_next_message(
		&mut self,
		bytes: &[u8],
	) -> Result<Option<MessagePayload>, ChunkDeserializationError> {
		let result = self.push(bytes).and_then(|()| self.read_message());
		if result.is_err() {
			self.streams = None;
			self.assembly_bytes = 0;
			self.buffer = BytesMut::new();
			self.slabs = Slabs::default();
		}
		result
	}

	pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<(), ChunkDeserializationError> {
		if self.streams.is_none() {
			return Err(ChunkDeserializationError::Poisoned);
		}
		if bytes.len() > MAX_INPUT_BYTES - self.buffer.len() {
			return Err(ChunkDeserializationError::InputLimit);
		}
		self.buffer.extend_from_slice(bytes);
		Ok(())
	}

	fn read_message(&mut self) -> Result<Option<MessagePayload>, ChunkDeserializationError> {
		let streams = self.streams.as_mut().ok_or(ChunkDeserializationError::Poisoned)?;
		while let Some(&basic) = self.buffer.first() {
			// The cursor is speculative until a complete chunk arrives. Even a
			// fragmented extended header needs at most 18 bytes reparsed.
			let mut cursor = &self.buffer[1..];
			let csid = match basic & 63 {
				0 if !cursor.is_empty() => 64 + u32::from(cursor.get_u8()),
				1 if cursor.len() >= 2 => 64 + u32::from(cursor.get_u16_le()),
				0 | 1 => break,
				id => u32::from(id),
			};
			let format = match basic >> 6 {
				0 => ChunkHeaderFormat::Full,
				1 => ChunkHeaderFormat::TimeDeltaWithoutMessageStreamId,
				2 => ChunkHeaderFormat::TimeDeltaOnly,
				_ => ChunkHeaderFormat::Empty,
			};
			let slot = streams.slot(csid, format)?;
			let Some(header) = slot.parse_header(format, &mut cursor) else {
				break;
			};
			let length = header.message_length as usize;
			let first = slot.data.is_empty();
			if !first
				&& (header.message_length != slot.header.message_length
					|| header.message_type_id != slot.header.message_type_id
					|| header.message_stream_id != slot.header.message_stream_id
					|| header.timestamp != slot.header.timestamp)
			{
				return Err(ChunkDeserializationError::InconsistentMessage { csid });
			}
			if first && length > self.max_chunk_size && length > MAX_ASSEMBLY_BYTES - self.assembly_bytes {
				return Err(ChunkDeserializationError::AssemblyLimit);
			}
			let mut chunk = (length - slot.data.len()).min(self.max_chunk_size);
			if cursor.len() < chunk {
				break;
			}
			if first && chunk != length {
				// The declaration fits. Discard cached capacity before it could
				// deny a legitimate reservation, then reparse this one header.
				if self.slabs.extra > MAX_ASSEMBLY_BYTES - self.assembly_bytes - length {
					self.slabs = Slabs::default();
					streams.trim();
					continue;
				}
				self.assembly_bytes += length;
				slot.data = self.slabs.take(length);
			}
			slot.header = header;
			if first && chunk == length {
				self.buffer.advance(self.buffer.len() - cursor.len());
				return Ok(Some(slot.message(self.buffer.split_to(length).freeze())));
			}

			// Stay on this slot across consecutive one-byte type 3 continuations.
			// Skip repeated extended timestamps without applying the delta again.
			let continuation = if header.timestamp_field >= MAX_INITIAL_TIMESTAMP {
				5
			} else {
				1
			};
			loop {
				slot.append(
					&cursor[..chunk],
					&mut self.slabs,
					MAX_ASSEMBLY_BYTES - self.assembly_bytes,
				);
				cursor = &cursor[chunk..];
				if slot.data.len() == length {
					self.buffer.advance(self.buffer.len() - cursor.len());
					self.assembly_bytes -= length;
					let data = self.slabs.finish(mem::take(&mut slot.data));
					return Ok(Some(slot.message(data)));
				}
				chunk = (length - slot.data.len()).min(self.max_chunk_size);
				if csid >= DIRECT as u32 || cursor.len() < continuation + chunk || cursor[0] != (0xc0 | csid as u8) {
					break;
				}
				cursor = &cursor[continuation..];
			}
			self.buffer.advance(self.buffer.len() - cursor.len());
		}
		Ok(None)
	}

	pub(crate) fn set_max_chunk_size(&mut self, new_size: usize) -> Result<(), ChunkDeserializationError> {
		if !(1..=super::MAX_CHUNK_SIZE as usize).contains(&new_size) {
			return Err(ChunkDeserializationError::InvalidMaxChunkSize { chunk_size: new_size });
		}
		self.max_chunk_size = new_size;
		Ok(())
	}

	/// Discard an incomplete payload but retain header history.
	pub(crate) fn abort(&mut self, csid: u32) {
		if let Some(slot) = self.streams.as_mut().and_then(|s| s.get_mut(csid))
			&& !slot.data.is_empty()
		{
			let length = slot.header.message_length as usize;
			self.assembly_bytes -= length;
			self.slabs.extra -= slot.data.capacity().saturating_sub(length);
			slot.data = BytesMut::new();
		}
	}

	#[cfg(any(test, feature = "fuzz"))]
	pub(crate) fn assert_bounded(&self) {
		assert!(self.buffer.len() <= MAX_INPUT_BYTES);
		let mut charged = 0;
		let mut extra = 0;
		for (index, slab) in self.slabs.idle.iter().enumerate() {
			if !slab.is_empty() {
				assert_eq!(slab.len().next_power_of_two(), 1 << index);
				extra += 1 << index;
			}
		}
		if let Some(streams) = &self.streams {
			assert_eq!(streams.count, streams.slots().count());
			assert!(streams.count <= MAX_CHUNK_STREAMS);
			for slot in streams.slots() {
				if !slot.data.is_empty() {
					let length = slot.header.message_length as usize;
					assert!(slot.data.len() < length);
					assert!(slot.data.capacity() <= length.next_power_of_two());
					charged += length;
					extra += slot.data.capacity().saturating_sub(length);
				} else {
					assert_eq!(slot.data.capacity(), 0);
				}
			}
		}
		assert_eq!(charged, self.assembly_bytes);
		assert_eq!(extra, self.slabs.extra);
		assert!(charged + extra <= MAX_ASSEMBLY_BYTES);
	}
}

impl CsidSlot {
	fn message(&self, data: Bytes) -> MessagePayload {
		MessagePayload {
			timestamp: self.header.timestamp,
			type_id: self.header.message_type_id,
			message_stream_id: self.header.message_stream_id,
			data,
		}
	}

	fn parse_header(&self, format: ChunkHeaderFormat, bytes: &mut &[u8]) -> Option<ChunkHeader> {
		let mut header = self.header;
		if format != ChunkHeaderFormat::Empty {
			header.timestamp_field = bytes.try_get_uint(3).ok()? as u32;
		}
		if matches!(
			format,
			ChunkHeaderFormat::Full | ChunkHeaderFormat::TimeDeltaWithoutMessageStreamId
		) {
			header.message_length = bytes.try_get_uint(3).ok()? as u32;
			header.message_type_id = bytes.try_get_u8().ok()?;
		}
		if format == ChunkHeaderFormat::Full {
			header.message_stream_id = bytes.try_get_u32_le().ok()?;
		}
		// Keep the marker in history even when the extended value is smaller.
		let time = if header.timestamp_field == MAX_INITIAL_TIMESTAMP {
			bytes.try_get_u32().ok()?
		} else {
			header.timestamp_field
		};
		if format == ChunkHeaderFormat::Full {
			header.timestamp = RtmpTimestamp::new(time);
		} else if format != ChunkHeaderFormat::Empty || self.data.is_empty() {
			header.timestamp = header.timestamp + time;
		}
		Some(header)
	}

	fn append(&mut self, chunk: &[u8], slabs: &mut Slabs, available: usize) {
		let needed = self.data.len() + chunk.len();
		if needed > self.data.capacity() {
			// Grow from received bytes only. Charge any rounding past the
			// declaration, falling back to its exact size under pressure.
			let length = self.header.message_length as usize;
			let rounded = needed.next_power_of_two();
			let extra = rounded.saturating_sub(length);
			let capacity = if extra <= available - slabs.extra {
				slabs.extra += extra;
				rounded
			} else {
				length
			};
			let mut slab = BytesMut::with_capacity(capacity);
			slab.extend_from_slice(&self.data);
			self.data = slab;
		}
		self.data.extend_from_slice(chunk);
	}
}

#[cfg(test)]
mod test;
