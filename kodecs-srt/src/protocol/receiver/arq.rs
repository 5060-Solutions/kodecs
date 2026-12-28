use std::{
	fmt,
	hash::{Hash, Hasher},
	ops::Range,
	time::Duration,
};

use bytes::Bytes;

use crate::{
	Instant, api,
	options::PacketCount,
	packet::*,
	protocol::{
		receiver::{
			DataPacketAction, DataPacketError,
			buffer::{MessageError, ReceiveBuffer},
		},
		time::{Rtt, RttEstimate, TimeBase},
	},
};

pub(crate) struct AutomaticRepeatRequestAlgorithm {
	/// When packets arrived, which measures their speed and the capacity of the link.
	arrivals: api::Arrivals,

	/// https://tools.ietf.org/html/draft-gg-udt-03#page-12
	/// Receiver's Loss List: It is a list of tuples whose values include:
	/// the sequence numbers of detected lost data packets and the latest
	/// feedback time of each tuple. Values are stored in the increasing
	/// order of packet sequence numbers.
	receive_buffer: ReceiveBuffer,

	/// https://tools.ietf.org/html/draft-gg-udt-03#page-12
	/// ACK History Window: A circular array of each sent ACK and the time
	/// it is sent out. The most recent value will overwrite the oldest
	/// one if no more free space in the array.
	acks: api::Acks,

	rtt: RttEstimate,

	/// The most loss list entries a NAK carries: as many as fit the negotiated payload.
	nak_capacity: usize,
}

impl AutomaticRepeatRequestAlgorithm {
	#[cfg(test)]
	pub(crate) fn new(
		peer_clock: TimeBase,
		tsbpd_latency: Duration,
		too_late_packet_drop: bool,
		init_seq_num: SeqNumber,
		buffer_size_packets: PacketCount,
	) -> Self {
		Self::with_link(
			peer_clock,
			tsbpd_latency,
			too_late_packet_drop,
			init_seq_num,
			buffer_size_packets,
			Rtt::default(),
			usize::MAX,
		)
	}

	/// A receiver starting from the handshake's `rtt`, whose NAKs carry at most `nak_capacity`
	/// loss list entries.
	pub(crate) fn with_link(
		peer_clock: TimeBase,
		tsbpd_latency: Duration,
		too_late_packet_drop: bool,
		init_seq_num: SeqNumber,
		buffer_size_packets: PacketCount,
		rtt: Rtt,
		nak_capacity: usize,
	) -> Self {
		Self {
			arrivals: api::Arrivals::new(),
			receive_buffer: ReceiveBuffer::new(
				peer_clock,
				tsbpd_latency,
				too_late_packet_drop,
				init_seq_num,
				buffer_size_packets,
			),
			acks: api::Acks::new(tsbpd_latency.as_nanos()),
			rtt: RttEstimate::guessed(rtt),
			// A range takes two entries, so a NAK always fits one.
			nak_capacity: nak_capacity.max(2),
		}
	}

	pub(crate) fn permanent_drops(&self) -> u64 {
		self.receive_buffer.permanent_drops()
	}

	#[cfg(any(test, feature = "fuzz"))]
	pub(crate) fn assert_bounded(&self) {
		self.receive_buffer.assert_bounded();
	}

	/// Whether every received message was released or dropped. Only this matters once the
	/// network is gone.
	pub(crate) fn is_drained(&self) -> bool {
		self.receive_buffer.is_drained()
	}

	/// Drop what only another packet could complete, once none can arrive.
	pub(crate) fn finish(&mut self) {
		self.receive_buffer.finish();
	}

	/// Whether a packet is missing, which the NAK timer reports.
	pub(crate) fn has_loss(&self) -> bool {
		self.receive_buffer.has_loss()
	}

	pub(crate) fn unacked_packet_count(&self) -> u32 {
		self.acks.waiting(self.receive_buffer.next())
	}

	pub(crate) fn next_message_release_time(&self) -> Option<Instant> {
		self.receive_buffer.next_message_release_time()
	}

	pub(crate) fn clear(&mut self) {
		self.receive_buffer.clear();
		self.acks.reset(self.receive_buffer.next());
	}

	pub(crate) fn sample_drift(&mut self, now: Instant, ts: TimeStamp) -> bool {
		self.receive_buffer.sample_drift(now, ts)
	}

	pub(crate) fn on_full_ack_event(&mut self, now: Instant) -> Option<Acknowledgement> {
		// NOTE: if a Full ACK is sent when the receive buffer is full, the Sender will stall
		if self.receive_buffer.buffer_available() == 0 {
			return None;
		}

		let round_trip = self.rtt.rtt().mean_as_duration().as_nanos();
		let number = self.acks.full(now.nanos(), round_trip, self.receive_buffer.next())?;
		let fasn = FullAckSeqNumber::new(number)?;

		let arrival_speed = self.arrivals.speed();
		let estimated_link_capacity = arrival_speed.and(self.arrivals.capacity());

		// The wire carries each rate only after the ones before it, so the byte rate goes only
		// with a link capacity, and that only with a packet rate.
		let statistics = AckStatistics {
			rtt: self.rtt.rtt(),
			buffer_available: self.receive_buffer.buffer_available() as u32,
			packet_receive_rate: arrival_speed.map(|(packets, _)| packets),
			estimated_link_capacity,
			data_receive_rate: estimated_link_capacity.and(arrival_speed.map(|(_, bytes)| bytes)),
		};

		Some(Acknowledgement::Full(
			self.receive_buffer.next_ack_dsn(),
			statistics,
			fasn,
		))
	}

	pub(crate) fn on_nak_event(&mut self, now: Instant) -> Option<CompressedLossList> {
		self.receive_buffer
			.prepare_loss_list(now, self.rtt.rtt().mean(), self.nak_capacity)
	}

	pub(crate) fn handle_data_packet(
		&mut self,
		now: Instant,
		packet: DataPacket,
	) -> Result<DataPacketAction, DataPacketError> {
		let seq_number = packet.seq_number;
		let size = packet.payload.len();
		let action = match self.receive_buffer.push_packet(now, packet)? {
			DataPacketAction::Received { lrsn, recovered } => {
				if !recovered {
					let size = size.try_into().unwrap_or(u32::MAX);
					self.arrivals.arrive(now.nanos(), seq_number.as_raw(), size);
				}
				self.next_light_ack(lrsn, recovered)
			}
			action => action,
		};
		Ok(action)
	}

	fn next_light_ack(&mut self, lrsn: SeqNumber, recovered: bool) -> DataPacketAction {
		use DataPacketAction::*;
		if self.acks.light(self.receive_buffer.next()) {
			ReceivedWithLightAck {
				light_ack: lrsn,
				recovered,
			}
		} else {
			Received { lrsn, recovered }
		}
	}

	/// The new estimate, if the ACK2 measures a round trip.
	pub(crate) fn handle_ack2_packet(&mut self, now: Instant, ack_seq_num: FullAckSeqNumber) -> Option<Rtt> {
		let sample = self.acks.answer(now.nanos(), ack_seq_num.into())?;
		self.rtt.update(sample);
		Some(self.rtt.rtt())
	}

	pub(crate) fn handle_drop_request(&mut self, _now: Instant, range: Range<SeqNumber>) -> usize {
		self.receive_buffer.drop_packets(range)
	}

	#[cfg(test)]
	pub(crate) fn buffer_available(&self) -> usize {
		self.receive_buffer.buffer_available()
	}

	pub(crate) fn pop_next_message(&mut self, now: Instant) -> Result<Option<(Instant, Bytes)>, MessageError> {
		self.receive_buffer.pop_next_message(now)
	}

	pub(crate) fn rx_acknowledged_time(&self) -> Duration {
		self.receive_buffer.rx_acknowledged_time()
	}
}

impl Clone for AutomaticRepeatRequestAlgorithm {
	fn clone(&self) -> Self {
		Self {
			arrivals: self.arrivals.copy(),
			receive_buffer: self.receive_buffer.clone(),
			acks: self.acks.copy(),
			rtt: self.rtt,
			nak_capacity: self.nak_capacity,
		}
	}
}

impl PartialEq for AutomaticRepeatRequestAlgorithm {
	fn eq(&self, other: &Self) -> bool {
		self.arrivals.state() == other.arrivals.state()
			&& self.receive_buffer == other.receive_buffer
			&& self.acks.state() == other.acks.state()
			&& self.rtt == other.rtt
			&& self.nak_capacity == other.nak_capacity
	}
}

impl Eq for AutomaticRepeatRequestAlgorithm {}

impl Hash for AutomaticRepeatRequestAlgorithm {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.arrivals.state().hash(state);
		self.receive_buffer.hash(state);
		self.acks.state().hash(state);
		self.rtt.hash(state);
		self.nak_capacity.hash(state);
	}
}

impl fmt::Debug for AutomaticRepeatRequestAlgorithm {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_struct("AutomaticRepeatRequestAlgorithm")
			.field("arrival_speed", &self.arrivals.speed())
			.field("link_capacity", &self.arrivals.capacity())
			.field("receive_buffer", &self.receive_buffer)
			.field("first_ack", &self.acks.first())
			.field("acks", &self.acks.len())
			.field("rtt", &self.rtt)
			.field("nak_capacity", &self.nak_capacity)
			.finish()
	}
}

#[cfg(test)]
mod test;
