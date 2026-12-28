use bytes::Bytes;

use crate::{api, connection::ConnectionSettings, options::PacketSize, packet::*};

#[derive(Debug)]
pub(super) struct Encapsulation {
	remote_socket_id: SocketId,
	max_packet_size: PacketSize,
	next_message_number: MsgNumber,
	next_sequence_number: SeqNumber,
}

impl Encapsulation {
	pub(super) fn new(settings: &ConnectionSettings) -> Self {
		assert!(settings.max_payload_size.0 > 0, "negotiated payload must be nonzero");
		Self {
			remote_socket_id: settings.remote_sockid,
			max_packet_size: settings.max_payload_size,
			next_sequence_number: settings.init_seq_num,
			next_message_number: MsgNumber::new_truncate(0),
		}
	}

	/// In the case of a message longer than the packet size,
	/// It will be split into multiple packets
	pub(super) fn encapsulate(&mut self, timestamp: TimeStamp, data: Bytes) -> impl Iterator<Item = DataPacket> + '_ {
		MessageEncapsulationIterator {
			timestamp,
			message_number: self.next_message_number.increment(),
			remaining: data,
			first: true,
			last: false,
			remote_socket_id: self.remote_socket_id,
			max_packet_size: self.max_packet_size,
			next_sequence_number: &mut self.next_sequence_number,
		}
	}
}

struct MessageEncapsulationIterator<'a> {
	next_sequence_number: &'a mut SeqNumber,
	remote_socket_id: SocketId,
	max_packet_size: PacketSize,
	remaining: Bytes,
	first: bool,
	last: bool,
	message_number: MsgNumber,
	timestamp: TimeStamp,
}

impl<'a> Iterator for MessageEncapsulationIterator<'a> {
	type Item = DataPacket;

	fn next(&mut self) -> Option<Self::Item> {
		if self.last {
			return None;
		}
		let piece = api::fragment(self.remaining.len(), self.max_packet_size.into(), self.first);
		let payload = self.remaining.split_to(piece.size);
		let message_loc = PacketLocation::from_bits_truncate(piece.location);
		self.first = false;
		self.last = message_loc.contains(PacketLocation::LAST);

		Some(DataPacket {
			dest_sockid: self.remote_socket_id,
			in_order_delivery: false,
			encryption: DataEncryption::None,
			retransmitted: false,
			message_number: self.message_number,
			seq_number: self.next_sequence_number.increment(),
			timestamp: self.timestamp,
			message_loc,
			payload,
		})
	}
}

#[cfg(test)]
mod encapsulation {
	use super::*;

	fn new_encapsulation() -> Encapsulation {
		Encapsulation {
			remote_socket_id: SocketId(2),
			max_packet_size: PacketSize(1024),
			next_message_number: MsgNumber(1),
			next_sequence_number: SeqNumber(0),
		}
	}

	#[test]
	fn empty_message() {
		let data = Bytes::from_static(&[0u8; 0]);

		let mut encapsulation = new_encapsulation();

		assert_eq!(encapsulation.encapsulate(TimeStamp::MAX, data).count(), 1);
	}

	#[test]
	fn large_message() {
		let data = Bytes::from_static(&[0u8; 10240]);

		let mut encapsulation = new_encapsulation();

		assert_eq!(encapsulation.encapsulate(TimeStamp::MAX, data).count(), 10);
	}
}
