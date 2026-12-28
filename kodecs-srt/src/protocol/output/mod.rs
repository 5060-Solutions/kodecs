use std::{collections::VecDeque, fmt, time::Duration};

use crate::{
	Instant, api,
	connection::ConnectionSettings,
	packet::*,
	protocol::time::{TimeBase, Timer},
};

pub(crate) const KEEPALIVE: Duration = Duration::from_secs(1);

/// The control packets that wait to leave, which [`api::Queue`] bounds whatever the peer sends.
pub(crate) struct Output {
	remote_sockid: SocketId,
	time_base: TimeBase,
	/// Says where each packet goes, and knows them in the same order.
	queue: api::Queue,
	packets: VecDeque<ControlPacket>,
	/// The most drop requests and NAKs, for [`Self::assert_bounded`].
	#[cfg(any(test, feature = "fuzz"))]
	most: (usize, usize),
	pub(crate) keepalive: Timer,
}

impl Output {
	pub(crate) fn new(settings: &ConnectionSettings) -> Self {
		Self {
			remote_sockid: settings.remote_sockid,
			time_base: TimeBase::new(settings.socket_start_time),
			queue: api::Queue::new(settings.max_recv_payload_size.into(), settings.recv_buffer_size.into()),
			packets: VecDeque::new(),
			#[cfg(any(test, feature = "fuzz"))]
			most: {
				let payload = usize::from(settings.max_recv_payload_size);
				let words = (payload / size_of::<u32>()).max(2);
				(
					(payload + ControlPacket::HEADER_SIZE) / ControlPacket::DROP_REQUEST_SIZE,
					usize::from(settings.recv_buffer_size).div_ceil(words - 1) + 1,
				)
			},
			keepalive: Timer::new(settings.peer_last_seen, KEEPALIVE),
		}
	}

	pub(crate) fn is_empty(&self) -> bool {
		self.packets.is_empty()
	}

	/// How many drop requests may answer a NAK.
	pub(crate) fn drop_slots(&self, nak: &CompressedLossList) -> usize {
		self.queue.drop_slots(nak.words().len())
	}

	pub(crate) fn send_control(&mut self, now: Instant, control: ControlTypes) {
		self.queue_control(now, control, false);
	}

	/// Only the initial listener response jumps the queue.
	pub(crate) fn send_control_first(&mut self, now: Instant, control: ControlTypes) {
		self.queue_control(now, control, true);
	}

	fn queue_control(&mut self, now: Instant, control: ControlTypes, first: bool) {
		let place = match &control {
			ControlTypes::Nak(nak) => {
				let words = nak.words();
				let (Some(first), Some(last)) = (words.first(), words.last()) else {
					return;
				};
				self.queue.push_nak(words.len(), *first, *last)
			}
			control => self.queue.push(kind(control), first),
		};
		match (place, &control) {
			(api::Place::Back, _) => {}
			(api::Place::Replace(i), _) => drop(self.packets.remove(i)),
			(api::Place::Merge(i), ControlTypes::Nak(next)) => {
				if let ControlTypes::Nak(report) = &mut self.packets[i].control_type {
					report.extend(next);
				}
				return;
			}
			(api::Place::Merge(_) | api::Place::Full, _) => return,
		}
		let packet = self.stamp(now, control);
		if first {
			self.packets.push_front(packet);
		} else {
			self.packets.push_back(packet);
		}
	}

	fn stamp(&self, now: Instant, control_type: ControlTypes) -> ControlPacket {
		ControlPacket {
			timestamp: self.time_base.timestamp_from(now),
			dest_sockid: self.remote_sockid,
			control_type,
		}
	}

	pub(crate) fn shutdown(&mut self, now: Instant) {
		self.clear();
		self.send_control(now, ControlTypes::Shutdown);
	}

	pub(crate) fn clear(&mut self) {
		self.queue.clear();
		self.packets.clear();
	}

	pub(crate) fn sent(&mut self, now: Instant) {
		self.keepalive.reset(now);
	}

	pub(crate) fn next_packet(&self) -> Option<&ControlPacket> {
		self.packets.front()
	}

	pub(crate) fn pop_packet(&mut self) -> Option<ControlPacket> {
		self.queue.pop();
		self.packets.pop_front()
	}

	/// Panics if the queue lost track of the packets, or holds more than it may of a kind.
	#[cfg(any(test, feature = "fuzz"))]
	pub(crate) fn assert_bounded(&self) {
		assert_eq!(self.queue.len(), self.packets.len());
		let kinds: Vec<_> = self.packets.iter().map(|packet| kind(&packet.control_type)).collect();
		let count = |matches: fn(&api::Kind) -> bool| kinds.iter().filter(|kind| matches(kind)).count();
		assert!(count(|kind| matches!(kind, api::Kind::Drop(..))) <= self.most.0);
		assert!(count(|kind| matches!(kind, api::Kind::Nak)) <= self.most.1);
		for (i, kind) in kinds.iter().enumerate() {
			assert!(matches!(kind, api::Kind::Nak) || !kinds[..i].contains(kind));
		}
	}
}

fn kind(control: &ControlTypes) -> api::Kind {
	use api::Kind;
	match control {
		ControlTypes::Nak(_) => Kind::Nak,
		ControlTypes::DropRequest { range, .. } => Kind::Drop(range.start().as_raw(), range.end().as_raw()),
		ControlTypes::Ack(ack) if ack.full_ack_seq_number().is_some() => Kind::Ack,
		ControlTypes::Ack(_) => Kind::LightAck,
		ControlTypes::Ack2(_) => Kind::Ack2,
		ControlTypes::KeepAlive => Kind::KeepAlive,
		ControlTypes::Shutdown => Kind::Shutdown,
		ControlTypes::Handshake(_) => Kind::Handshake,
		ControlTypes::Srt(SrtControlPacket::KeyRefreshRequest(_)) => Kind::KeyRequest,
		ControlTypes::Srt(SrtControlPacket::KeyRefreshResponse(_)) => Kind::KeyResponse,
		ControlTypes::CongestionWarning | ControlTypes::PeerError(_) | ControlTypes::Srt(_) => {
			unreachable!("an open connection never sends {control:?}")
		}
	}
}

impl fmt::Debug for Output {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_struct("Output")
			.field("remote_sockid", &self.remote_sockid)
			.field("packets", &self.packets)
			.field("keepalive", &self.keepalive)
			.finish()
	}
}
