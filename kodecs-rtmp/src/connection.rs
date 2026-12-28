use crate::Error;
use crate::api::{Control, Flow};
use crate::chunk_io::{ChunkDeserializer, ChunkSerializer};
use crate::messages::RtmpMessage;
use crate::time::RtmpTimestamp;

/// One connection's chunk codec and flow control, which both sides share.
pub(crate) struct Connection {
	pub(crate) serializer: ChunkSerializer,
	pub(crate) deserializer: ChunkDeserializer,
	pub(crate) flow: Flow,
}

impl Default for Connection {
	fn default() -> Self {
		Self {
			serializer: ChunkSerializer::default(),
			deserializer: ChunkDeserializer::default(),
			flow: Flow::new(),
		}
	}
}

impl Connection {
	pub(crate) fn send(
		&mut self,
		message: RtmpMessage,
		timestamp: RtmpTimestamp,
		stream_id: u32,
		force_uncompressed: bool,
	) -> Result<Vec<u8>, Error> {
		let payload = message.into_message_payload(timestamp, stream_id)?;
		Ok(self.serializer.serialize(&payload, force_uncompressed)?)
	}

	pub(crate) fn acknowledge(&mut self, timestamp: RtmpTimestamp) -> Result<Option<Vec<u8>>, Error> {
		self.flow
			.acknowledge()
			.map(|sequence_number| self.send(RtmpMessage::Acknowledgement { sequence_number }, timestamp, 0, false))
			.transpose()
	}

	/// Announces how many bytes we may send before the peer must acknowledge them.
	pub(crate) fn window_acknowledgement(
		&mut self,
		size: u32,
		timestamp: RtmpTimestamp,
		force_uncompressed: bool,
	) -> Result<Vec<u8>, Error> {
		let packet = self.send(
			RtmpMessage::WindowAcknowledgement { size },
			timestamp,
			0,
			force_uncompressed,
		)?;
		self.flow.announce(size);
		Ok(packet)
	}

	/// The window we last announced to the peer, if any.
	pub(crate) fn announced_window(&self) -> Option<u32> {
		self.flow.announced()
	}

	pub(crate) fn control(&mut self, message: Control, now: RtmpTimestamp) -> Result<Option<Vec<u8>>, Error> {
		match message {
			Control::Abort(id) => self.deserializer.abort(id),
			Control::Chunk(size) => self.deserializer.set_max_chunk_size(size as usize)?,
			other => {
				if let Some(reply) = self.flow.control(other) {
					return self.send(reply.into(), now, 0, false).map(Some);
				}
			}
		}
		Ok(None)
	}
}

#[cfg(test)]
mod test;
