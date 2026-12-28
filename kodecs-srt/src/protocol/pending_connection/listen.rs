use std::net::SocketAddr;

use crate::{
	Instant,
	access::{CoreRejectReason, RejectReason},
	api::{self, Phase, Step},
	connection::Opened,
	options::{Encryption, KeySize, StreamId},
	packet::*,
	protocol::handshake::Handshake,
	rng::Rng,
	settings::ConnInitSettings,
};

use super::{
	ConnectError,
	hsv5::{gen_access_control_response, segment_size},
};

/// A listener's end of one caller's handshake, waiting for its conclusion and then for the
/// application's answer.
#[derive(Debug)]
pub(crate) struct Listen<S> {
	init_settings: ConnInitSettings,
	local_sockid: SocketId,
	/// Draws the keys this side sends later.
	rng: Rng,
	state: S,
}

#[derive(Debug)]
pub(crate) struct ConclusionWait {
	from: SocketAddr,
	cookie: i32,
}

#[derive(Debug)]
pub(crate) struct AccessControlWait {
	conclusion: ConclusionWait,
	timestamp: TimeStamp,
	shake: HandshakeControlInfo,
	arrived: Instant,
}

#[derive(Debug)]
pub(crate) enum ListenPacketOutcome {
	/// The caller waits for an answer, and asks for this stream.
	RequestAccess(Box<Listen<AccessControlWait>>, Option<StreamId>),
	/// It asked for what this crate can't serve. Send it the refusal.
	Reject(Packet),
	NotHandled(#[cfg_attr(not(test), expect(dead_code, reason = "verified by handshake unit tests"))] ConnectError),
}

/// The answer to an induction from `shake`: upgrade it to HSv5 and hand back `cookie`.
pub(crate) fn induction_response(
	settings: &ConnInitSettings,
	local_sockid: SocketId,
	timestamp: TimeStamp,
	shake: HandshakeControlInfo,
	cookie: i32,
) -> Packet {
	Packet::Control(ControlPacket {
		timestamp,
		dest_sockid: shake.socket_id,
		control_type: ControlTypes::Handshake(HandshakeControlInfo {
			syn_cookie: cookie,
			socket_id: local_sockid,
			max_segment_size: segment_size(settings, shake.max_segment_size),
			max_flow_size: crate::options::PacketCount(api::limits(settings.max_flow_size.0, shake.max_flow_size.0)),
			info: HandshakeVsInfo::V5(HsV5Info::default()),
			..shake
		}),
	})
}

fn make_rejection(
	local_sockid: SocketId,
	response_to: HandshakeControlInfo,
	timestamp: TimeStamp,
	reason: RejectReason,
) -> Packet {
	ControlPacket {
		timestamp,
		dest_sockid: response_to.socket_id,
		control_type: ControlTypes::Handshake(HandshakeControlInfo {
			socket_id: local_sockid,
			..response_to.into_rejection(reason)
		}),
	}
	.into()
}

impl Listen<ConclusionWait> {
	/// A listener that has already answered an induction from `from` with `cookie`, and now waits
	/// for the conclusion.
	pub(crate) fn concluding(
		init_settings: ConnInitSettings,
		local_sockid: SocketId,
		rng: Rng,
		from: SocketAddr,
		cookie: i32,
	) -> Self {
		Listen {
			init_settings,
			local_sockid,
			rng,
			state: ConclusionWait { from, cookie },
		}
	}

	pub(crate) fn handle_packet(self, now: Instant, packet: Packet) -> ListenPacketOutcome {
		let (timestamp, shake) = match super::handshake(packet) {
			Ok(hs) => hs,
			Err(e) => return ListenPacketOutcome::NotHandled(e),
		};
		let local_sockid = self.local_sockid;
		let refuse =
			|shake, reason| ListenPacketOutcome::Reject(make_rejection(local_sockid, shake, timestamp, reason));
		match api::advance(Phase::Listener(self.state.cookie), (&shake).into(), true) {
			Step::WrongCookie => ListenPacketOutcome::NotHandled(ConnectError::InvalidHandshakeCookie(
				self.state.cookie,
				shake.syn_cookie,
			)),
			Step::WrongVersion => {
				ListenPacketOutcome::NotHandled(ConnectError::UnsupportedProtocolVersion(shake.info.version()))
			}
			Step::Rogue => refuse(shake, CoreRejectReason::Rogue.into()),
			Step::Unsupported(feature) => refuse(shake, Unsupported::from_core(feature).reject_reason()),
			Step::RequestAccess => {
				let HandshakeVsInfo::V5(info) = &shake.info else {
					return refuse(shake, ServerRejectReason::Version.into());
				};

				let Ok(stream_id) = info.sid.clone().map(TryInto::try_into).transpose() else {
					return refuse(shake, CoreRejectReason::Rogue.into());
				};
				let next = Listen {
					init_settings: self.init_settings,
					local_sockid,
					rng: self.rng,
					state: AccessControlWait {
						conclusion: self.state,
						timestamp,
						shake,
						arrived: now,
					},
				};
				ListenPacketOutcome::RequestAccess(Box::new(next), stream_id)
			}
			_ => ListenPacketOutcome::NotHandled(ConnectError::ConclusionExpected),
		}
	}
}

impl Listen<AccessControlWait> {
	/// When the conclusion arrived.
	pub(crate) fn arrived(&self) -> Instant {
		self.state.arrived
	}

	/// The size of the keys the caller sent, if it sent any.
	pub(crate) fn key_size(&self) -> Option<KeySize> {
		let HandshakeVsInfo::V5(info) = &self.state.shake.info else {
			return None;
		};
		let Some(SrtControlPacket::KeyRefreshRequest(keys)) = &info.ext_km else {
			return None;
		};
		u16::try_from(keys.key_len())
			.ok()
			.and_then(|length| KeySize::try_from(length).ok())
	}

	/// Refuse the caller with `reason`, returning what to tell it.
	pub(crate) fn reject(self, reason: RejectReason) -> Packet {
		let AccessControlWait { timestamp, shake, .. } = self.state;
		make_rejection(self.local_sockid, shake, timestamp, reason)
	}

	/// Open the connection under `encryption`, or in plaintext. Fails if the caller asked for something
	/// else, with the refusal to send it.
	///
	/// The connection's clock starts when the conclusion arrived, and reads the caller's from its stamp.
	/// It sends the response itself, stamped as it leaves: libsrt anchors the listener's clock at the
	/// response's arrival, so a stamp from before a slow verdict would delay its playout by the wait.
	pub(crate) fn accept(mut self, encryption: Option<Encryption>) -> Result<Opened, (Box<Packet>, RejectReason)> {
		let AccessControlWait {
			conclusion,
			timestamp,
			shake,
			arrived,
		} = self.state;
		let response = gen_access_control_response(
			arrived,
			timestamp,
			&mut self.init_settings,
			self.local_sockid,
			&mut self.rng,
			conclusion.from,
			&shake,
			encryption,
		);
		let (hsv5, settings, cipher) = match response {
			Ok(accepted) => accepted,
			Err(reason) => {
				let refusal = make_rejection(self.local_sockid, shake, timestamp, reason);
				return Err((Box::new(refusal), reason));
			}
		};
		let response = ControlTypes::Handshake(HandshakeControlInfo {
			syn_cookie: conclusion.cookie,
			socket_id: self.local_sockid,
			max_segment_size: segment_size(&self.init_settings, shake.max_segment_size),
			max_flow_size: settings.max_flow_size,
			info: hsv5,
			shake_type: ShakeType::Conclusion,
			..shake // TODO: this will pass peer wrong
		});
		Ok(Opened {
			settings,
			cipher,
			handshake: Handshake::Listener {
				response: Box::new(response),
				sent: false,
			},
		})
	}
}

#[cfg(test)]
mod test;
