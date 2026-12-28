//! Rust resources held across HSv5 transitions. Negotiation is in handshake.rt.
use super::{ConnectError, HandshakeError};
use crate::{
	Instant,
	api::{self, Access, Agreement, Answer, Block, Direction, Offer, Transmission},
	connection::ConnectionSettings,
	options::*,
	packet::*,
	protocol::time::TimeBase,
	rng::Rng,
	settings::*,
};
use std::{net::SocketAddr, time::Duration};

fn direction(settings: &ConnInitSettings) -> Direction {
	match settings.encryption.as_ref().map(|k| k.direction) {
		None => Direction::Plain,
		Some(MediaDirection::Send) => Direction::Send,
		Some(MediaDirection::Receive) => Direction::Receive,
	}
}

fn handshake_flags(settings: &ConnInitSettings) -> SrtShakeFlags {
	SrtShakeFlags::from_bits_retain(api::advertise(direction(settings)))
}

fn wire_latency(latency: Duration) -> Duration {
	Duration::from_millis(api::wire_millis(latency.as_micros() as u64))
}

pub(super) fn segment_size(settings: &ConnInitSettings, mss: PacketSize) -> PacketSize {
	PacketSize(api::limits(settings.max_segment_size.0, mss.0))
}

fn local_offer(settings: &ConnInitSettings) -> Offer {
	Offer {
		segment: settings.max_segment_size.0,
		flow: settings.max_flow_size.0,
		send_ms: api::wire_millis(settings.send_latency.as_micros() as u64),
		receive_ms: api::wire_millis(settings.recv_latency.as_micros() as u64),
		flags: api::advertise(direction(settings)),
	}
}

fn negotiate(settings: &ConnInitSettings, peer: &HandshakeControlInfo, info: &HsV5Info) -> (Agreement, Transmission) {
	use SrtControlPacket::*;
	let (hs, block) = match info.ext_hs {
		Some(HandshakeRequest(hs)) => (Some(hs), Block::Request),
		Some(HandshakeResponse(hs)) => (Some(hs), Block::Response),
		_ => (None, Block::Missing),
	};
	let keys = match info.ext_km {
		Some(KeyRefreshRequest(_)) => Block::Request,
		Some(_) => Block::Response,
		None => Block::Missing,
	};
	let flags = hs.map_or(0, |h| h.flags.bits());
	let offer = Offer {
		segment: peer.max_segment_size.0,
		flow: peer.max_flow_size.0,
		send_ms: hs.map_or(0, |h| h.send_latency.as_millis() as u64),
		receive_ms: hs.map_or(0, |h| h.recv_latency.as_millis() as u64),
		flags,
	};
	(
		api::negotiate(local_offer(settings), offer, settings.max_payload_size.0),
		Transmission { hs: block, keys, flags },
	)
}

struct Opening<'a> {
	peer: &'a HandshakeControlInfo,
	remote: SocketAddr,
	local_sockid: SocketId,
	now: Instant,
	timestamp: TimeStamp,
	start: Instant,
	rtt: Duration,
}

impl Opening<'_> {
	fn settings(self, settings: &ConnInitSettings, agreed: Agreement) -> ConnectionSettings {
		ConnectionSettings {
			remote: self.remote,
			rtt: self.rtt,
			socket_start_time: self.start,
			peer_clock: TimeBase::at(self.now, self.timestamp),
			remote_sockid: self.peer.socket_id,
			init_seq_num: self.peer.init_seq_num,
			max_flow_size: PacketCount(agreed.flow),
			max_payload_size: PacketSize(agreed.payload),
			max_recv_payload_size: PacketSize(agreed.receive_payload),
			send_tsbpd_latency: Duration::from_millis(agreed.send_ms),
			recv_tsbpd_latency: Duration::from_millis(agreed.receive_ms),
			local_sockid: self.local_sockid,
			recv_buffer_size: settings.recv_buffer_size,
			send_buffer_size: settings.send_buffer_size,
			peer_idle_timeout: settings.peer_idle_timeout,
			too_late_packet_drop: agreed.drop_late,
			peer_too_late_packet_drop: agreed.peer_drops_late,
			peer_last_seen: self.now,
		}
	}
}

type Accepted = (HandshakeVsInfo, ConnectionSettings, Option<CipherSettings>);

#[expect(clippy::too_many_arguments, reason = "the handshake's parts, once per connection")]
pub(super) fn gen_access_control_response(
	now: Instant,
	timestamp: TimeStamp,
	settings: &mut ConnInitSettings,
	local_sockid: SocketId,
	rng: &mut Rng,
	from: SocketAddr,
	peer: &HandshakeControlInfo,
	encryption: Option<Encryption>,
) -> Result<Accepted, RejectReason> {
	settings.encryption = encryption;
	let HandshakeVsInfo::V5(info) = &peer.info else {
		return Err(ServerRejectReason::Version.into());
	};
	let (agreed, request) = negotiate(settings, peer, info);
	let (cipher, ext_km) = match api::access(agreed, direction(settings), request) {
		Access::Plain => (None, None),
		Access::Rogue => return Err(CoreRejectReason::Rogue.into()),
		Access::Unsecure => return Err(CoreRejectReason::Unsecure.into()),
		Access::BadMode => return Err(ServerRejectReason::BadMode.into()),
		Access::Unwrap => {
			let (Some(ks), Some(SrtControlPacket::KeyRefreshRequest(km))) = (&settings.encryption, &info.ext_km) else {
				return Err(CoreRejectReason::Unsecure.into());
			};
			// Check the actual key length against the listener minimum, independently
			// of the key size advertised in the header. Echo only after unwrapping.
			let cipher = CipherSettings::new(ks, &settings.key_refresh, km, rng).map_err(|error| match error {
				KeyMaterialError::KeyTooShort => CoreRejectReason::Unsecure,
				_ => CoreRejectReason::BadSecret,
			})?;
			(Some(cipher), Some(SrtControlPacket::KeyRefreshResponse(km.clone())))
		}
	};
	// Stateless inductions yield no RTT sample. Use libsrt's initial estimate.
	const INITIAL_RTT: Duration = Duration::from_millis(100);
	let opened = Opening {
		peer,
		remote: from,
		local_sockid,
		now,
		timestamp,
		start: now.saturating_sub(INITIAL_RTT / 2),
		rtt: INITIAL_RTT,
	}
	.settings(settings, agreed);
	Ok((
		HandshakeVsInfo::V5(HsV5Info {
			key_size: cipher
				.as_ref()
				.map_or(KeySize::Unspecified, |c| c.stream_keys.key_size()),
			ext_hs: Some(SrtControlPacket::HandshakeResponse(SrtHandshake {
				version: SrtVersion::CURRENT,
				flags: handshake_flags(settings),
				send_latency: opened.send_tsbpd_latency,
				recv_latency: opened.recv_tsbpd_latency,
			})),
			ext_km,
			sid: info.sid.clone(),
			..Default::default()
		}),
		opened,
		cipher,
	))
}

#[derive(Debug)]
pub(super) struct StartedInitiator {
	sent_keys: Option<KeyingMaterialMessage>,
	cipher: Option<CipherSettings>,
	settings: ConnInitSettings,
	initiate_time: Instant,
}

pub(super) fn start_hsv5_initiation(
	settings: ConnInitSettings,
	streamid: Option<String>,
	now: Instant,
	cipher: Option<CipherSettings>,
) -> (HandshakeVsInfo, StartedInitiator) {
	// An empty stream id has no SID extension: a zero-length block is malformed on the wire.
	let streamid = streamid.filter(|id| !id.is_empty());
	let sent_keys = cipher.as_ref().and_then(CipherSettings::wrap_keying_material);

	(
		HandshakeVsInfo::V5(HsV5Info {
			key_size: settings
				.encryption
				.as_ref()
				.map_or(KeySize::Unspecified, |ks| ks.key_size),
			ext_hs: Some(SrtControlPacket::HandshakeRequest(SrtHandshake {
				version: SrtVersion::CURRENT,
				flags: handshake_flags(&settings),
				send_latency: wire_latency(settings.send_latency),
				recv_latency: wire_latency(settings.recv_latency),
			})),
			ext_km: sent_keys
				.clone()
				.map(|km| SrtControlPacket::KeyRefreshRequest(Box::new(km))),
			sid: streamid,
			unsupported: None,
			oversized_sid: false,
		}),
		StartedInitiator {
			sent_keys,
			cipher,
			settings,
			initiate_time: now,
		},
	)
}

pub(super) enum Reply {
	Open(Agreement),
	Ignore,
	Unexpected(ConnectError),
}

impl StartedInitiator {
	pub(super) fn check(&self, peer: &HandshakeControlInfo) -> Result<Reply, HandshakeError> {
		let HandshakeVsInfo::V5(info) = &peer.info else {
			return Ok(Reply::Unexpected(ConnectError::UnsupportedProtocolVersion(
				peer.info.version(),
			)));
		};
		let (agreed, reply) = negotiate(&self.settings, peer, info);
		// Compare the wrapped bytes in the shell. Never expose the keys to the core.
		let echoed = matches!((&self.sent_keys, &info.ext_km),
            (Some(sent), Some(SrtControlPacket::KeyRefreshResponse(keys))) if sent == keys.as_ref());
		match api::answer(
			peer.into(),
			agreed,
			direction(&self.settings),
			reply,
			self.sent_keys.is_some(),
			echoed,
		) {
			Answer::Open => Ok(Reply::Open(agreed)),
			Answer::Ignore => Ok(Reply::Ignore),
			Answer::FlowWindow => Err(HandshakeError::FlowWindow),
			Answer::Unsupported(feature) => Err(HandshakeError::Unsupported(Unsupported::from_core(feature))),
			Answer::PacketSize => Err(HandshakeError::PacketSize(peer.max_segment_size.0)),
			Answer::Encryption => Err(HandshakeError::Encryption),
			Answer::MissingHandshake => Ok(Reply::Unexpected(ConnectError::ExpectedExtFlags)),
			Answer::ExpectedResponse => Ok(Reply::Unexpected(ConnectError::ExpectedHsResp)),
			Answer::Direction => Err(HandshakeError::Direction),
		}
	}

	pub(super) fn finish(
		self,
		agreed: Agreement,
		peer: &HandshakeControlInfo,
		remote: SocketAddr,
		local_sockid: SocketId,
		now: Instant,
		timestamp: TimeStamp,
	) -> (ConnectionSettings, Option<CipherSettings>) {
		let opened = Opening {
			peer,
			remote,
			local_sockid,
			now,
			timestamp,
			start: self.initiate_time,
			rtt: now - self.initiate_time,
		}
		.settings(&self.settings, agreed);
		(opened, self.cipher)
	}
}

#[cfg(test)]
mod test;
