mod payloads;
use payloads::Payloads;

use std::{
	fmt,
	hash::{Hash, Hasher},
	ops::Range,
	time::Duration,
};

use bytes::{Bytes, BytesMut};

use super::{DataPacketAction, DataPacketError};
use crate::{Instant, api, options::PacketCount, packet::*, protocol::time::TimeBase};

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct MessageError {
	pub too_late_packets: Range<SeqNumber>,
	pub delay: TimeSpan,
}

/// The packets that wait for their playout. [`api::Store`] knows them by their places in the
/// stream, and decides what is missing, due, or too late.
pub(super) struct ReceiveBuffer {
	store: api::Store,
	payloads: Payloads,
}

impl ReceiveBuffer {
	pub(super) fn new(
		peer_clock: TimeBase,
		tsbpd_latency: Duration,
		too_late_packet_drop: bool,
		init_seq_num: SeqNumber,
		max_buffer_size: PacketCount,
	) -> Self {
		let playout = api::Playout {
			sequence: init_seq_num.as_raw(),
			packets: max_buffer_size.into(),
			latency: tsbpd_latency.as_nanos(),
			drops_late: too_late_packet_drop,
		};
		Self {
			store: api::Store::new(playout, peer_clock.0),
			payloads: Payloads::default(),
		}
	}

	fn sequence(&self, place: u64) -> SeqNumber {
		SeqNumber::new_truncate(self.store.sequence(place))
	}

	/// Whether every packet that arrived was released or dropped.
	pub(super) fn is_drained(&self) -> bool {
		self.store.is_drained()
	}

	/// The place of the first loss in the stream, or the next packet's without one.
	pub(super) fn next(&self) -> u64 {
		self.store.next()
	}

	/// Data Sequence Number of the packet following the last acknowledged packet: the first loss,
	/// or the next packet without one.
	pub(super) fn next_ack_dsn(&self) -> SeqNumber {
		self.sequence(self.next())
	}

	/// Panics if the store and the payloads disagree on what arrived.
	#[cfg(any(test, feature = "fuzz"))]
	pub(super) fn assert_bounded(&self) {
		let (start, end) = (self.store.start(), self.store.end());
		assert_eq!((end - start) as usize, self.store.len());
		assert!((start..=end).contains(&self.next()));
		let mut held = 0;
		for place in start..end {
			assert_eq!(self.store.holds(place), self.payloads.holds(place), "place {place}");
			held += usize::from(self.store.holds(place));
		}
		assert_eq!(held, self.payloads.len(), "a payload outlives its packet");
		assert_eq!(held == 0, self.is_drained());
		assert_eq!(self.store.pages(), self.payloads.pages());
		assert!(self.store.pages() <= self.store.len().div_ceil(64) + 1);
	}

	/// Whether a packet is missing.
	pub(super) fn has_loss(&self) -> bool {
		self.store.has_loss()
	}

	/// Discard everything buffered, moving past it so a late copy is not taken as new.
	pub(super) fn clear(&mut self) {
		self.store.clear();
		self.payloads.advance(self.store.start());
	}

	/// Drop what only another packet could complete, once none can arrive, so the buffer drains as
	/// soon as the rest is due.
	pub(super) fn finish(&mut self) {
		let end = self.store.finish();
		self.payloads.truncate(end);
		self.payloads.advance(self.store.start());
	}

	/// Whether the drift of a packet the peer stamped `ts` as it left moves its clock.
	pub(super) fn sample_drift(&mut self, now: Instant, ts: TimeStamp) -> bool {
		self.store.drift(now.nanos(), ts.as_micros()) != 0
	}

	/// Buffer available, in packets
	pub(super) fn buffer_available(&self) -> usize {
		self.store.available()
	}

	pub(super) fn permanent_drops(&self) -> u64 {
		self.store.drops()
	}

	pub(super) fn push_packet(&mut self, now: Instant, data: DataPacket) -> Result<DataPacketAction, DataPacketError> {
		let seq_number = data.seq_number;
		let arrival = api::Arrival {
			stamp: data.timestamp.as_micros(),
			message: data.message_number.as_raw(),
			first: data.message_loc.contains(PacketLocation::FIRST),
			last: data.message_loc.contains(PacketLocation::LAST),
		};
		let stored = self.store.push(now.nanos(), seq_number.as_raw(), arrival);
		let place = match stored {
			api::Stored::Late => {
				return Err(DataPacketError::PacketTooLate {
					seq_number,
					seq_number_0: self.sequence(self.store.start()),
				});
			}
			api::Stored::Full => {
				return Err(DataPacketError::BufferFull {
					seq_number,
					buffer_size: self.store.len(),
				});
			}
			api::Stored::Early(buffer_required) => {
				return Err(DataPacketError::PacketTooEarly {
					seq_number,
					buffer_available: self.store.available(),
					buffer_required,
				});
			}
			api::Stored::Duplicate => return Err(DataPacketError::DiscardedDuplicate { seq_number }),
			api::Stored::Next(place) | api::Stored::Repaired(place) | api::Stored::Gap(_, place) => place,
		};
		// Storing it can drop what precedes it, or itself.
		let start = self.store.start();
		self.payloads.advance(start);
		if place >= start {
			self.payloads.insert(place, data.payload);
		}
		Ok(match stored {
			api::Stored::Gap(first, _) => DataPacketAction::ReceivedWithLoss((self.sequence(first)..seq_number).into()),
			stored => DataPacketAction::Received {
				lrsn: self.next_ack_dsn(),
				recovered: matches!(stored, api::Stored::Repaired(_)),
			},
		})
	}

	pub(super) fn pop_next_message(&mut self, now: Instant) -> Result<Option<(Instant, Bytes)>, MessageError> {
		let result = match self.store.pop(now.nanos()) {
			api::Pop::Wait => Ok(None),
			api::Pop::Message(time, start, count) => {
				Ok(Some((Instant::from_nanos(time), self.take_message(start, count))))
			}
			api::Pop::Late(start, end, by) => Err(MessageError {
				too_late_packets: self.sequence(start)..self.sequence(end),
				delay: TimeSpan::from_micros(by),
			}),
		};
		self.payloads.advance(self.store.start());
		result
	}

	fn take_message(&mut self, start: u64, count: usize) -> Bytes {
		let mut take = |place| self.payloads.take(place).expect("a packet has its payload");
		let first = take(start);
		if count == 1 {
			return first;
		}
		let mut message = BytesMut::from(&first[..]);
		for place in start + 1..start + count as u64 {
			message.extend_from_slice(&take(place));
		}
		message.freeze()
	}

	/// The losses due feedback at `now`, in at most `capacity` loss list entries.
	pub(super) fn prepare_loss_list(
		&mut self,
		now: Instant,
		rtt_mean: TimeSpan,
		capacity: usize,
	) -> Option<CompressedLossList> {
		let due = self
			.store
			.report(now.nanos(), rtt_mean.as_duration().as_nanos(), capacity);
		let number = SeqNumber::new_truncate;
		CompressedLossList::try_from_ranges(due.into_iter().map(|(first, end)| number(first)..number(end)))
	}

	/// Returns how many packets were actually dropped
	pub(super) fn drop_packets(&mut self, range: Range<SeqNumber>) -> usize {
		let count = self.store.forget(range.start.as_raw(), range.end.as_raw());
		self.payloads.advance(self.store.start());
		count as usize
	}

	pub(super) fn next_message_release_time(&self) -> Option<Instant> {
		self.store.next_release().map(Instant::from_nanos)
	}

	pub(super) fn rx_acknowledged_time(&self) -> Duration {
		Duration::from_micros(self.store.duration().into())
	}
}

impl Clone for ReceiveBuffer {
	fn clone(&self) -> Self {
		Self {
			store: self.store.copy(),
			payloads: self.payloads.clone(),
		}
	}
}

impl PartialEq for ReceiveBuffer {
	fn eq(&self, other: &Self) -> bool {
		self.store.state() == other.store.state() && self.payloads == other.payloads
	}
}

impl Eq for ReceiveBuffer {}

impl Hash for ReceiveBuffer {
	fn hash<H: Hasher>(&self, state: &mut H) {
		self.store.state().hash(state);
		self.payloads.hash(state);
	}
}

impl fmt::Debug for ReceiveBuffer {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_struct("ReceiveBuffer")
			.field("start", &self.sequence(self.store.start()))
			.field("next", &self.next_ack_dsn())
			.field("end", &self.sequence(self.store.end()))
			.field("losses", &self.store.losses())
			.field("drops", &self.store.drops())
			.field("payloads", &self.payloads)
			.finish()
	}
}

#[cfg(test)]
mod test;
