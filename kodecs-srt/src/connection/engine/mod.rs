//! The transport of an open connection, once its handshake is over.

mod status;
use status::ConnectionStatus;

use std::{
	fmt::{self, Debug},
	net::SocketAddr,
	time::Duration,
};

use bytes::Bytes;

use super::Reason;
use crate::{
	Instant,
	access::CoreRejectReason,
	api,
	instant::duration,
	options::*,
	packet::*,
	protocol::{
		handshake::Handshake,
		output::Output,
		receiver::{Receiver, ReceiverContext},
		sender::{Action as MediaAction, Sender, SenderContext},
		time::{Rtt, TimeBase, Timers},
	},
	settings::CipherSettings,
	statistics::SocketStatistics,
};

/// A completed handshake. Pass it to [`Engine::new`] to start exchanging media.
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct Opened {
	/// Parameters agreed during the handshake and local buffering policy.
	pub(crate) settings: ConnectionSettings,
	/// The keys, if the connection is encrypted, which only its media direction gets.
	pub(crate) cipher: Option<CipherSettings>,
	pub(crate) handshake: Handshake,
}

/// Negotiated transport parameters and local limits for one peer.
#[derive(Debug, Eq, PartialEq, Clone)]
pub(crate) struct ConnectionSettings {
	/// Peer address for outgoing datagrams and incoming source checks.
	pub(crate) remote: SocketAddr,

	/// The socket id of the UDT entity on the other side
	pub(crate) remote_sockid: SocketId,

	/// The local UDT socket id
	pub(crate) local_sockid: SocketId,

	/// The time that this socket started at, used to develop timestamps
	/// This is precisely the time that the Initiator sends the first packet (or an approximation if not the initiator, assuming symmetrical latency)
	pub(crate) socket_start_time: Instant,

	/// The peer's clock, as its conclusion read when it arrived.
	pub(crate) peer_clock: TimeBase,

	/// Initial round-trip time. The caller measures it during the handshake. The listener uses 100 ms.
	pub(crate) rtt: Duration,

	/// The first sequence number that will be sent/received
	pub(crate) init_seq_num: SeqNumber,

	/// Maximum outgoing payload in bytes per packet. Larger messages are split.
	pub(crate) max_payload_size: PacketSize,

	/// The largest payload the peer may send: the negotiated MSS less the headers. A larger
	/// data packet is refused before it is decrypted or buffered.
	pub(crate) max_recv_payload_size: PacketSize,

	/// The maximum flow size
	pub(crate) max_flow_size: PacketCount,

	/// Negotiated delay from local source time to peer delivery.
	pub(crate) send_tsbpd_latency: Duration,
	/// Delay from the peer's source timestamp to local delivery, negotiated for incoming media.
	pub(crate) recv_tsbpd_latency: Duration,

	/// Whether the local receiver may skip late data.
	pub(crate) too_late_packet_drop: bool,
	/// Whether the peer can skip late data we send.
	pub(crate) peer_too_late_packet_drop: bool,
	/// Last peer activity during connection establishment.
	pub(crate) peer_last_seen: Instant,

	/// How long the peer may stay silent before network I/O stops and buffered media drains.
	pub(crate) peer_idle_timeout: Duration,

	/// Size of the receive buffer, in packets
	pub(crate) recv_buffer_size: PacketCount,
	/// Size of the send buffer, in packets
	pub(crate) send_buffer_size: PacketCount,
}

/// The transport of one open connection, which [`Connection`](super::Connection) drives.
#[derive(Debug)]
pub(crate) struct Engine {
	settings: ConnectionSettings,
	/// The one direction media flows in, if the connection is encrypted.
	encrypted: Option<MediaDirection>,
	timers: Timers,
	handshake: Handshake,
	handshake_retry: Option<Instant>,
	output: Output,
	sender: Sender,
	receiver: Receiver,
	stats: SocketStatistics,
	status: ConnectionStatus,
}

/// Media as logs show it: its time and length, never its bytes.
struct Media<'a>(&'a (Instant, Bytes));

impl Debug for Media<'_> {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{:?} {} bytes", self.0.0, self.0.1.len())
	}
}

impl Engine {
	/// Start a session from the completed caller or listener handshake.
	pub(crate) fn new(opened: Opened) -> Self {
		let settings = opened.settings;
		let encrypted = opened.cipher.as_ref().map(|cipher| cipher.direction);
		let (send_cipher, receive_cipher) = match opened.cipher {
			Some(cipher) if cipher.direction == MediaDirection::Send => (Some(cipher), None),
			cipher => (None, cipher),
		};

		Self {
			encrypted,
			handshake: opened.handshake,
			handshake_retry: None,
			output: Output::new(&settings),
			status: ConnectionStatus::new(settings.send_tsbpd_latency * 2, settings.recv_tsbpd_latency * 2),
			timers: Timers::new(
				settings.peer_last_seen,
				settings.peer_idle_timeout,
				&Rtt::initial(settings.rtt),
				Sender::initial_period(settings.max_payload_size),
			),
			stats: SocketStatistics::new(),
			receiver: Receiver::new(&settings, receive_cipher),
			sender: Sender::new(&settings, send_cipher),
			settings,
		}
	}

	/// Whether the protocol is still active, including while draining. Queued packets may outlive it.
	pub(crate) fn is_open(&self) -> bool {
		self.status.is_open()
	}

	/// Why the connection is closing or closed, or `None` before either.
	pub(crate) fn close_cause(&self) -> Option<Reason> {
		self.status.close_cause()
	}

	/// Return the parameters used to initialize this connection.
	pub(crate) fn settings(&self) -> &ConnectionSettings {
		&self.settings
	}

	/// The keys of whichever direction owns them.
	#[cfg(any(test, feature = "fuzz"))]
	pub(crate) fn stream_keys(&self) -> Option<&crate::protocol::encryption::stream::StreamEncryptionKeys> {
		self.sender.stream_keys().or(self.receiver.decryption.stream_keys())
	}

	/// Panics if the send or receive buffer escapes its own capacity or ordering.
	#[cfg(any(test, feature = "fuzz"))]
	pub(crate) fn assert_bounded(&self) {
		self.sender.assert_bounded();
		self.output.assert_bounded();
		self.receiver.arq.assert_bounded();
	}

	/// How many more packets the receive buffer has room for.
	#[cfg(test)]
	pub(crate) fn receive_buffer_available(&self) -> usize {
		self.receiver.arq.buffer_available()
	}

	/// The counters so far, with the elapsed time and buffers measured at `now`.
	pub(crate) fn snapshot(&self, now: Instant) -> SocketStatistics {
		SocketStatistics {
			elapsed_time: now - self.settings.socket_start_time,
			tx_buffered_time: self.sender.tx_buffered_time(),
			tx_buffered_data: self.sender.tx_buffered_packets(),
			tx_buffered_bytes: self.sender.tx_buffered_bytes(),
			rx_acknowledged_time: self.receiver.rx_acknowledged_time(),
			..self.stats.clone()
		}
	}

	/// Append a single UDP payload that fits the current segment. Return
	/// the repair bytes charged to this batch, or None to end it.
	pub(super) fn transmit(&mut self, now: Instant, budget: u64, room: usize, buf: &mut Vec<u8>) -> Option<u64> {
		if let api::Hear::Silent = self.status.hear(now, &self.timers) {
			self.on_silence(now);
		}
		if let Some(response) = self.handshake.take_unsent() {
			self.output.send_control_first(now, response);
		}
		if self.status.sending() {
			self.sender().expire(now);
			self.sender.set_repair_budget(budget);
			self.timers.advance_snd(now, self.sender.ready());
		}
		let sent = self.write_packet(now, room, buf);
		self.timers.trim_snd(self.sender.ready());
		sent
	}

	/// What leaves next. `idle` says that the sender has nothing for now.
	fn leave(&self, now: Instant, idle: bool) -> api::Leave {
		self.status.leave(now, &self.timers, &self.output, idle)
	}

	fn write_packet(&mut self, now: Instant, room: usize, buf: &mut Vec<u8>) -> Option<u64> {
		let mut next = self.leave(now, false);
		if let api::Leave::Media = next {
			match self.sender.transmit(now, self.status.sender_deadline(), room) {
				MediaAction::Leave => return None,
				MediaAction::Idle => {}
				MediaAction::Close => self.abort(now, api::Cause::Protocol),
				MediaAction::Announce(km) => self.output.send_control(
					now,
					ControlTypes::Srt(SrtControlPacket::KeyRefreshRequest(Box::new(km))),
				),
				MediaAction::Data(data, keys) => {
					keys.serialize(data, buf);
					let bytes = data.wire_size() as u64;
					self.timers.sent();
					self.output.sent(now);
					self.stats.tx_all_packets += 1;
					self.stats.tx_all_bytes += bytes;
					self.stats.tx_data += 1;
					self.stats.tx_bytes += bytes;
					tracing::debug!(socket_id = ?self.settings.local_sockid, ?data, "send");
					if data.retransmitted {
						self.stats.tx_retransmit_data += 1;
						self.stats.tx_retransmit_bytes += bytes;
						return Some(data.payload.len() as u64);
					}
					self.stats.tx_unique_data += 1;
					self.stats.tx_encrypted_data += u64::from(data.encryption != DataEncryption::None);
					return Some(0);
				}
			}
			next = self.leave(now, true);
		}
		if let api::Leave::KeepAlive = next {
			self.output.send_control(now, ControlTypes::KeepAlive);
		}
		let control = self.output.next_packet()?;
		let start = buf.len();
		control.serialize(buf);
		if buf.len() - start > room {
			buf.truncate(start);
			return None;
		}
		let packet = self.output.pop_packet().expect("control serialized");
		self.output.sent(now);
		self.stats.tx_all_packets += 1;
		self.stats.tx_all_bytes += packet.wire_size() as u64;
		match &packet.control_type {
			ControlTypes::Ack(ack) => {
				self.stats.tx_ack += 1;
				self.stats.tx_light_ack += u64::from(matches!(ack, Acknowledgement::Lite(_)));
			}
			ControlTypes::Nak(_) => self.stats.tx_nak += 1,
			ControlTypes::Ack2(_) => self.stats.tx_ack2 += 1,
			ControlTypes::Handshake(_) => {
				self.handshake_retry = Some(Instant::from_nanos(api::answers_from(now.nanos())))
			}
			_ => {}
		}
		self.debug(now, "send", &packet);
		Some(0)
	}

	#[cfg(test)]
	fn next_packet(&mut self, now: Instant) -> Option<Packet> {
		let mut buf = Vec::new();
		self.transmit(now, u64::MAX, super::MAX_TRANSMIT, &mut buf)?;
		Some(Packet::parse(&mut &buf[..], false).unwrap())
	}

	/// Whether packets wait to be sent.
	pub(crate) fn has_output(&self) -> bool {
		!self.output.is_empty() || self.handshake.is_unsent()
	}

	/// Whether the handshake keyed this side to receive only, so it sends no media.
	pub(crate) fn is_receive_only(&self) -> bool {
		self.encrypted == Some(MediaDirection::Receive)
	}

	/// When the oldest message held is due for release, or for skipping what never arrived.
	pub(crate) fn next_release(&self) -> Option<Instant> {
		self.receiver.arq.next_message_release_time()
	}

	/// Take a complete message due at `now` and its source time, skipping lost data. Returns `None` if none is ready.
	pub(crate) fn next_data(&mut self, now: Instant) -> Option<(Instant, Bytes)> {
		if !self.is_open() {
			return None;
		}
		loop {
			let result = self.receiver.arq.pop_next_message(now);
			self.stats.record_receiver_drops(self.receiver.arq.permanent_drops());
			match result {
				Ok(Some(data)) => {
					self.debug(now, "output", &Media(&data));
					return Some(data);
				}
				Err(error) => {
					self.debug(now, "output", &error);
				}
				_ => return None,
			}
		}
	}

	fn sender_playout(&self) -> Option<Instant> {
		self.status.sender_deadline()?;
		self.sender.playout_deadline(self.settings.send_tsbpd_latency)
	}

	/// When the connection next needs a turn: the earliest deadline it schedules, each from the
	/// state that arms it, so a quiet connection sleeps until something is due. A message that was
	/// already due when the driver last asked for one waits for the driver's room, so it doesn't
	/// wake it: `offered` is when that was.
	pub(crate) fn next_timer(&self, now: Instant, offered: Option<Instant>) -> Instant {
		let sending = self.status.sending();
		let needs = api::Needs {
			send: sending
				.then(|| self.sender.wake(&self.timers.snd, now, self.status.sender_deadline()))
				.flatten()
				.map(Instant::nanos),
			message: self
				.next_release()
				.filter(|&release| Some(release) > offered)
				.map(Instant::nanos),
			lost: self.receiver.has_loss(),
			unacked: self.receiver.arq.unacked_packet_count() > 0,
			waits: self.waits(),
		};
		self.status.sleep(now, &self.timers, &self.output, needs)
	}

	/// What closing waits for.
	fn waits(&self) -> api::Waits {
		let quiet = self.output.is_empty();
		api::Waits {
			playout: self.sender_playout().map(Instant::nanos),
			flushed: self.sender.is_flushed() && quiet,
			drained: self.receiver.is_drained(),
			quiet,
		}
	}

	/// Run the timers due at `now`.
	pub(crate) fn run_timers(&mut self, now: Instant) {
		let mut turn = self.begin(now);
		if let api::Begin::Silent = turn {
			self.on_silence(now);
			turn = self.begin(now);
		}
		let (full_ack, nak) = match turn {
			api::Begin::Over | api::Begin::Silent => return,
			api::Begin::Draining(drained) => return self.on_drained(drained),
			api::Begin::Report(full_ack, nak) => (full_ack, nak),
		};
		if full_ack {
			self.receiver().on_full_ack_event(now);
		}
		if nak {
			self.receiver().on_nak_event(now);
		}
		self.sender().expire(now);
		let (ready, waits) = (self.sender.ready(), self.waits());
		let (drained, shutdown) = self.status.end(now, &mut self.timers.snd, ready, waits);
		self.on_drained(drained);
		if shutdown {
			self.output.send_control(now, ControlTypes::Shutdown);
		}
	}

	fn begin(&mut self, now: Instant) -> api::Begin {
		self.status.begin(now, &mut self.timers, self.receiver.is_drained())
	}

	/// A receiver out of time to drain loses the rest.
	fn on_drained(&mut self, drained: api::Drained) {
		let socket_id = self.settings.local_sockid;
		match drained {
			api::Drained::Waiting => {}
			api::Drained::Empty => tracing::info!(?socket_id, "receiver closed and flushed, connection is closed"),
			api::Drained::Late(late) => {
				let late = duration(late);
				tracing::info!(?socket_id, ?late, "receiver timed out flushing, connection is closed");
				self.receiver().on_close_timeout();
			}
		}
	}

	/// Queue `payload` for the peer to play a latency after `at`. Does nothing once closed or draining.
	/// A full send buffer evicts data and counts the loss in [`SocketStatistics::tx_dropped_data`].
	pub(crate) fn send(&mut self, now: Instant, at: Instant, payload: Bytes) {
		if !self.takes_input() {
			return;
		}
		let media = (at, payload);
		self.debug(now, "input", &Media(&media));
		self.sender().handle_data(now, media);
	}

	/// End the outgoing media and begin shutdown, once.
	pub(crate) fn close(&mut self, now: Instant) {
		if self.takes_input() {
			self.info(now, "closed data", &());
			self.status.on_data_stream_closed(now);
		}
	}

	/// Whether the application and the network still reach the protocol: it is neither closed nor
	/// draining what it already holds.
	fn takes_input(&self) -> bool {
		self.status.takes_input()
	}

	/// Take a datagram `from` sent. A malformed one is counted, and one arriving after the idle
	/// deadline cannot revive the peer.
	pub(crate) fn handle(&mut self, now: Instant, packet: Result<Packet, PacketParseError>, from: SocketAddr) {
		match self.status.hear(now, &self.timers) {
			api::Hear::Ignore => return,
			api::Hear::Silent => return self.on_silence(now),
			api::Hear::Take => {}
		}
		self.debug(now, "packet", &packet);
		match packet {
			Ok(packet) => self.handle_packet(now, packet, from),
			Err(error) => {
				self.stats.rx_parse_errors += 1;
				self.debug(now, "malformed packet", &error);
			}
		}
	}

	/// Close at once for `cause`, telling the peer unless the network is already gone. Does nothing
	/// once closed.
	///
	/// A caller whose response has yet to leave is refused instead: a SHUTDOWN means nothing to it
	/// before that, and after it, it would think it connected.
	pub(crate) fn abort(&mut self, now: Instant, cause: api::Cause) {
		match self.status.abort(self.handshake.is_unsent(), cause) {
			api::Bye::Nothing | api::Bye::Silent => {}
			api::Bye::Refuse => {
				if let Some(rejection) = self.handshake.take_rejection(CoreRejectReason::Close.into()) {
					self.output.clear();
					self.output.send_control(now, rejection);
				}
			}
			api::Bye::Shutdown => self.output.shutdown(now),
		}
	}

	/// Stop network traffic without another packet, dropping any queued, and let the receiver
	/// drain what arrived.
	pub(crate) fn disconnect(&mut self, now: Instant) {
		self.output.clear();
		self.handshake.take_unsent();
		if self.takes_input() {
			self.receiver().on_peer_gone();
			self.status.disconnect(now);
		}
	}

	/// The peer fell silent: stop network traffic, while the receiver drains what arrived.
	fn on_silence(&mut self, now: Instant) {
		self.output.shutdown(now);
		self.receiver().on_peer_gone();
	}

	fn handle_packet(&mut self, now: Instant, packet: Packet, from: SocketAddr) {
		let route = api::route(
			from == self.settings.remote,
			self.repeats_conclusion(&packet),
			self.settings.local_sockid.0,
			packet.dest_sockid().0,
			matches!(packet, Packet::Data(_)),
			self.encrypted != Some(MediaDirection::Send),
		);
		match route {
			api::Route::Stranger => return self.unsolicited(now, "invalid address", &(packet, from)),
			api::Route::WrongSocket => return self.unsolicited(now, "invalid socket id", &(packet, from)),
			api::Route::Repeat => {
				self.timers.peer_received(now);
				self.sender.peer_received();
				return self.handle_handshake_packet(now);
			}
			api::Route::Breach | api::Route::Take => {}
		}

		self.timers.peer_received(now);
		self.sender.peer_received();

		self.stats.rx_all_packets += 1;
		self.stats.rx_all_bytes += u64::try_from(packet.wire_size()).unwrap();
		match packet {
			Packet::Data(_) if matches!(route, api::Route::Breach) => self.abort(now, api::Cause::Protocol),
			Packet::Data(data) => self.receiver().handle_data_packet(now, data),
			Packet::Control(control) => self.handle_control_packet(now, control),
		}
	}

	/// Whether a caller still waits for the conclusion's answer, so it can't know our socket id.
	fn repeats_conclusion(&self, packet: &Packet) -> bool {
		if let Packet::Control(ControlPacket {
			control_type: ControlTypes::Handshake(request),
			..
		}) = packet
			&& let Handshake::Listener { response, .. } = &self.handshake
			&& let ControlTypes::Handshake(response) = response.as_ref()
		{
			request.shake_type == ShakeType::Conclusion
				&& request.socket_id == self.settings.remote_sockid
				&& request.init_seq_num == self.settings.init_seq_num
				&& request.syn_cookie == response.syn_cookie
		} else {
			false
		}
	}

	fn handle_control_packet(&mut self, now: Instant, control: ControlPacket) {
		use ControlTypes::*;
		match control.control_type {
			// sender-responsible packets
			Ack(ack) => self.sender().handle_ack_packet(now, ack),
			DropRequest { range, .. } => self.receiver().handle_drop_request(now, range),
			Handshake(_) => self.handle_handshake_packet(now),
			Nak(nak) => self.sender().handle_nak_packet(now, nak),
			// receiver-responsible
			Ack2(seq_num) => self.receiver().handle_ack2_packet(now, control.timestamp, seq_num),
			// both
			Shutdown => self.status.handle_shutdown_packet(now, self.settings.local_sockid),
			// This keeps the connection alive, and our idea of the peer's clock current.
			KeepAlive => self.receiver().sample_drift(now, control.timestamp),
			// libsrt sends a delay warning only to its file congestion controller, and a peer
			// error only when a file transfer fails, so live mode has nothing to do for either.
			CongestionWarning | PeerError(_) => self.unsolicited(now, "ignored control", &control),
			Srt(s) => self.handle_srt_control_packet(now, s),
		}
	}

	/// A listener repeats its response to a peer's handshake on an open connection.
	fn handle_handshake_packet(&mut self, now: Instant) {
		if let Handshake::Listener { response, sent } = &self.handshake
			&& api::answers(*sent, self.handshake_retry.map(Instant::nanos), now.nanos())
		{
			// Both paths share one reply. Leave half the caller retry
			// interval for acceptance delay and network jitter.
			self.handshake_retry = None;
			self.output.send_control(now, response.as_ref().clone());
		}
	}

	fn handle_srt_control_packet(&mut self, now: Instant, pack: SrtControlPacket) {
		use self::SrtControlPacket::*;
		match pack {
			HandshakeRequest(_) | HandshakeResponse(_) => self.unsolicited(now, "handshake", &pack),
			KeyRefreshRequest(_) if self.encrypted == Some(MediaDirection::Send) => {}
			KeyRefreshRequest(keying_material) => self.receiver().handle_key_refresh_request(now, *keying_material),
			KeyRefreshResponse(keying_material) => self.sender().handle_key_refresh_response(*keying_material),
			Reject | StreamId(_) => self.unsolicited(now, "unexpected SRT control", &pack),
		}
	}

	fn sender(&mut self) -> SenderContext<'_> {
		SenderContext::new(&mut self.timers, &mut self.output, &mut self.stats, &mut self.sender)
	}

	fn receiver(&mut self) -> ReceiverContext<'_> {
		ReceiverContext::new(&mut self.timers, &mut self.output, &mut self.stats, &mut self.receiver)
	}

	fn debug(&self, now: Instant, tag: &str, detail: &impl Debug) {
		tracing::debug!(
			elapsed = ?TimeSpan::from_interval(self.settings.socket_start_time, now),
			socket_id = ?self.settings.local_sockid,
			peer = %self.settings.remote,
			reason = tag,
			"{detail:?}"
		);
	}

	fn info(&self, now: Instant, tag: &str, detail: &impl Debug) {
		tracing::info!(
			elapsed = ?TimeSpan::from_interval(self.settings.socket_start_time, now),
			socket_id = ?self.settings.local_sockid,
			peer = %self.settings.remote,
			reason = tag,
			"{detail:?}"
		);
	}

	/// Count and ignore a packet the peer, or anyone spoofing it, had no business sending; at
	/// debug, since a sprayer would otherwise fill the log.
	fn unsolicited(&mut self, now: Instant, tag: &str, detail: &impl Debug) {
		self.stats.rx_unsolicited += 1;
		self.debug(now, tag, detail);
	}
}

#[cfg(test)]
mod model;
#[cfg(test)]
mod test;
