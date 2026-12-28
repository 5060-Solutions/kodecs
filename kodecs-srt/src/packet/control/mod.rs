mod loss_compression;
mod srt;

pub(crate) use srt::*;

use std::{
	convert::TryFrom,
	fmt::{self, Debug, Display, Formatter},
	iter::FromIterator,
	mem::size_of,
	net::{IpAddr, Ipv4Addr, Ipv6Addr},
	ops::{Add, Range, RangeInclusive, Sub},
};

use bytes::{Buf, BufMut};

use crate::{
	options::{KeySize, PacketCount, PacketSize},
	protocol::time::Rtt,
};

use super::*;

use loss_compression::compress_loss_list;

/// A UDP packet carrying control information
///
/// ```text
///  0                   1                   2                   3
///  0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1 2 3 4 5 6 7 8 9 0 1
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
///  |1|             Type            |            Reserved           |
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
///  |     |                    Additional Info                      |
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
///  |                            Time Stamp                         |
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
///  |                    Destination Socket ID                      |
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
///  |                                                               |
///  ~                 Control Information Field                     ~
///  |                                                               |
///  +-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+-+
/// ```
/// (from <https://tools.ietf.org/html/draft-gg-udt-03#page-5>)
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ControlPacket {
	/// The timestamp, relative to the socket start time (wrapping every 2^32 microseconds)
	pub(crate) timestamp: TimeStamp,

	/// The dest socket ID, used for multiplexing
	pub(crate) dest_sockid: SocketId,

	/// The extra data
	pub(crate) control_type: ControlTypes,
}

fn control_from_api(packet: crate::api::Control, is_ipv6: bool) -> Result<ControlPacket, PacketParseError> {
	use crate::api::Body as B;
	let body = match packet.body {
		B::Handshake(shake) => ControlTypes::Handshake(handshake_from_api(shake, is_ipv6)?),
		B::KeepAlive => ControlTypes::KeepAlive,
		B::Ack(seq, stats, full) => {
			let seq = SeqNumber::new_truncate(seq);
			let ack = match stats {
				None => Acknowledgement::Lite(seq),
				Some(stats) => {
					let rtt = Rtt::new(TimeSpan::from_micros(stats.mean), TimeSpan::from_micros(stats.variance))
						.ok_or(PacketParseError::NegativeRtt {
							mean: stats.mean,
							variance: stats.variance,
						})?;
					let a = AckStatistics {
						rtt,
						buffer_available: stats.buffer,
						packet_receive_rate: stats.packets,
						estimated_link_capacity: stats.capacity,
						data_receive_rate: stats.rate,
					};
					match FullAckSeqNumber::new(full) {
						Some(full) => Acknowledgement::Full(seq, a, full),
						None => Acknowledgement::Small(seq, a),
					}
				}
			};
			ControlTypes::Ack(ack)
		}
		B::Nak(words) => ControlTypes::Nak(CompressedLossList(words)),
		B::CongestionWarning => ControlTypes::CongestionWarning,
		B::Shutdown => ControlTypes::Shutdown,
		B::Ack2(seq) => ControlTypes::Ack2(FullAckSeqNumber::new(seq).ok_or(PacketParseError::ZeroAckSequenceNumber)?),
		B::DropRequest(msg, start, end) => ControlTypes::DropRequest {
			msg_to_drop: MsgNumber::new_truncate(msg),
			range: RangeInclusive::new(SeqNumber::new_truncate(start), SeqNumber::new_truncate(end)),
		},
		B::PeerError(code) => ControlTypes::PeerError(code),
		B::Srt(ext) => ControlTypes::Srt(ext.try_into()?),
	};
	Ok(ControlPacket {
		timestamp: TimeStamp::from_micros(packet.timestamp),
		dest_sockid: SocketId(packet.socket),
		control_type: body,
	})
}

fn handshake_from_api(shake: crate::api::Shake, is_ipv6: bool) -> Result<HandshakeControlInfo, PacketParseError> {
	let peer_addr = if is_ipv6 {
		IpAddr::V6(Ipv6Addr::from(shake.address))
	} else {
		// SRT puts an IPv4 address in the first little-endian word.
		let [a, b, c, d, ..] = shake.address;
		IpAddr::V4(Ipv4Addr::from(u32::from_le_bytes([a, b, c, d])))
	};
	let info = match shake.version {
		crate::api::Version::V4(socket) => {
			HandshakeVsInfo::V4(SocketType::from_u16(socket).map_err(PacketParseError::BadSocketType)?)
		}
		crate::api::Version::V5(info) => HandshakeVsInfo::V5(HsV5Info {
			key_size: KeySize::try_from(u16::from(info.key_size)).unwrap_or(KeySize::Unspecified),
			ext_hs: info.hs.map(TryInto::try_into).transpose()?,
			ext_km: info.km.map(TryInto::try_into).transpose()?,
			sid: match info.sid {
				Some(crate::api::Extension::Sid(bytes)) => {
					Some(String::from_utf8(bytes).map_err(|_| PacketParseError::StreamTypeNotUtf8)?)
				}
				Some(_) => return Err(PacketParseError::BadSrtExtensionMessage),
				None => None,
			},
			oversized_sid: info.oversized,
			unsupported: info.unsupported.map(Unsupported::from_core),
		}),
	};
	Ok(HandshakeControlInfo {
		init_seq_num: SeqNumber::new_truncate(shake.sequence),
		max_segment_size: PacketSize(u64::from(shake.segment)),
		max_flow_size: PacketCount(u64::from(shake.flow)),
		shake_type: ShakeType::try_from(shake.kind).map_err(PacketParseError::BadConnectionType)?,
		socket_id: SocketId(shake.socket),
		syn_cookie: shake.cookie,
		peer_addr,
		info,
	})
}

fn handshake_to_api(shake: &HandshakeControlInfo) -> crate::api::Shake {
	let address = match shake.peer_addr {
		IpAddr::V4(ip) => {
			let mut a = [0u8; 16];
			a[..4].copy_from_slice(&u32::from(ip).to_le_bytes());
			a
		}
		IpAddr::V6(ip) => ip.octets(),
	};
	let version = match &shake.info {
		HandshakeVsInfo::V4(socket) => crate::api::Version::V4(*socket as u16),
		HandshakeVsInfo::V5(info) => crate::api::Version::V5(crate::api::Extensions {
			key_size: info.key_size.as_raw(),
			hs: info.ext_hs.as_ref().map(Into::into),
			km: info.ext_km.as_ref().map(Into::into),
			sid: info
				.sid
				.as_ref()
				.map(|s| crate::api::Extension::Sid(s.as_bytes().to_vec())),
			oversized: false,
			unsupported: None,
		}),
	};
	crate::api::Shake {
		sequence: shake.init_seq_num.as_raw(),
		segment: shake.max_segment_size.0 as u32,
		flow: shake.max_flow_size.0 as u32,
		kind: shake.shake_type.into(),
		socket: shake.socket_id.0,
		cookie: shake.syn_cookie,
		address,
		version,
	}
}

fn control_to_api(packet: &ControlPacket) -> crate::api::Control {
	use crate::api::Body as B;
	let body = match &packet.control_type {
		ControlTypes::Handshake(shake) => B::Handshake(handshake_to_api(shake)),
		ControlTypes::KeepAlive => B::KeepAlive,
		ControlTypes::Ack(ack) => {
			let stats = ack.statistics().map(|s| crate::api::Stats {
				mean: s.rtt.mean().as_micros(),
				variance: s.rtt.variance().as_micros(),
				buffer: s.buffer_available,
				packets: s.packet_receive_rate,
				capacity: s.estimated_link_capacity,
				rate: s.data_receive_rate,
			});
			B::Ack(
				ack.ack_number().as_raw(),
				stats,
				ack.full_ack_seq_number().map(u32::from).unwrap_or(0),
			)
		}
		ControlTypes::Nak(list) => B::Nak(list.0.clone()),
		ControlTypes::CongestionWarning => B::CongestionWarning,
		ControlTypes::Shutdown => B::Shutdown,
		ControlTypes::Ack2(seq) => B::Ack2((*seq).into()),
		ControlTypes::DropRequest { msg_to_drop, range } => {
			B::DropRequest(msg_to_drop.as_raw(), range.start().as_raw(), range.end().as_raw())
		}
		ControlTypes::PeerError(code) => B::PeerError(*code),
		ControlTypes::Srt(ext) => B::Srt(ext.into()),
	};
	crate::api::Control {
		timestamp: packet.timestamp.as_micros(),
		socket: packet.dest_sockid.0,
		body,
	}
}

impl ControlPacket {
	pub(crate) const HEADER_SIZE: usize = super::Packet::HEADER_SIZE.0 as usize;
	pub(crate) const DROP_REQUEST_SIZE: usize = Self::HEADER_SIZE + 2 * size_of::<u32>();
}

/// The different kind of control packets
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ControlTypes {
	/// The control packet for initiating connections, type 0x0
	/// Does not use Additional Info
	Handshake(HandshakeControlInfo),

	/// To keep a connection alive
	/// Does not use Additional Info or Control Info, type 0x1
	KeepAlive,

	/// ACK packet, type 0x2
	Ack(Acknowledgement),

	/// NAK packet, type 0x3
	/// Additional Info isn't used
	Nak(CompressedLossList),

	// Congestion warning packet, type 0x4
	CongestionWarning,

	/// Shutdown packet, type 0x5
	Shutdown,

	/// Acknowledgement of Acknowledgement (ACK2) 0x6
	/// Additional Info (the i32) is the ACK sequence number to acknowldege
	Ack2(FullAckSeqNumber),

	/// Drop request, type 0x7
	DropRequest {
		/// The message to drop
		/// Stored in the "addditional info" field of the packet.
		msg_to_drop: MsgNumber,

		/// The range of sequence numbers in the message to drop
		range: RangeInclusive<SeqNumber>,
	},

	// Peer error, type 0x8
	PeerError(u32),

	/// Srt control packets
	/// These use the UDT extension type 0xFF
	Srt(SrtControlPacket),
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct HsV5Info {
	/// The advertised key size (`SRTO_PBKEYLEN`), `Unspecified` without one. The key material
	/// carries the size the keys actually have.
	pub key_size: KeySize,

	/// The extension HSReq/HSResp
	pub ext_hs: Option<SrtControlPacket>,

	/// The extension KMREQ/KMRSP
	pub ext_km: Option<SrtControlPacket>,

	/// The SID
	pub sid: Option<String>,
	/// The ID exceeded the wire limit. Refuse without retaining its bytes.
	pub oversized_sid: bool,

	/// A feature the peer asked for that this crate does not implement, which refuses the
	/// connection. Never serialized.
	pub unsupported: Option<Unsupported>,
}

/// An SRT feature a peer's handshake can ask for that this crate does not implement.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Unsupported {
	/// A congestion controller other than `live`.
	Congestion,
	/// A packet filter, such as FEC.
	Filter,
	/// Connection bonding.
	Group,
}

impl Unsupported {
	pub(crate) fn from_core(feature: crate::api::Unsupported) -> Self {
		match feature {
			crate::api::Unsupported::Congestion => Self::Congestion,
			crate::api::Unsupported::Filter => Self::Filter,
			crate::api::Unsupported::Group => Self::Group,
		}
	}

	pub(crate) fn into_core(self) -> crate::api::Unsupported {
		match self {
			Unsupported::Congestion => crate::api::Unsupported::Congestion,
			Unsupported::Filter => crate::api::Unsupported::Filter,
			Unsupported::Group => crate::api::Unsupported::Group,
		}
	}

	/// The reason to refuse it with, matching libsrt's.
	pub(crate) fn reject_reason(self) -> RejectReason {
		match self {
			Unsupported::Congestion => CoreRejectReason::Congestion,
			Unsupported::Filter => CoreRejectReason::Filter,
			Unsupported::Group => CoreRejectReason::Group,
		}
		.into()
	}
}

/// HS-version dependenent data
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum HandshakeVsInfo {
	V4(SocketType),
	V5(HsV5Info),
}

/// The control info for handshake packets
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct HandshakeControlInfo {
	/// The initial sequence number, usually randomly initialized
	pub init_seq_num: SeqNumber,

	/// Max packet size, including UDP/IP headers. 1500 by default
	pub max_segment_size: PacketSize,

	/// Max flow window size, by default 25600
	pub max_flow_size: PacketCount,

	/// Designates where in the handshake process this packet lies
	pub shake_type: ShakeType,

	/// The socket ID that this request is originating from
	pub socket_id: SocketId,

	/// SYN cookie
	///
	/// "generates a cookie value according to the client address and a
	/// secret key and sends it back to the client. The client must then send
	/// back the same cookie to the server."
	pub syn_cookie: i32,

	/// The IP address of the connecting client
	pub peer_addr: IpAddr,

	/// The rest of the data, which is HS version specific
	pub info: HandshakeVsInfo,
}

#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub(crate) struct AckStatistics {
	/// Round trip time+variance
	pub rtt: Rtt,
	/// available buffer, in packets
	pub buffer_available: u32,
	/// receive rate, in packets/sec
	pub packet_receive_rate: Option<u32>,
	/// Estimated Link capacity in packets/sec
	pub estimated_link_capacity: Option<u32>,
	/// Receive rate, in bytes/sec
	pub data_receive_rate: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug, Copy, Ord, PartialOrd, Hash)]
pub(crate) struct FullAckSeqNumber(u32);

/// Data included in a ACK packet. [spec](https://datatracker.ietf.org/doc/html/draft-sharabayko-mops-srt-00#section-3.2.3)
///
/// There are three types of ACK packets:
/// * Full - includes all the fields
/// * Lite - no optional fields
/// * Small - Includes rtt, rtt_variance, and buffer_available
///
/// However, these aren't necessarily clean categories--there may be some
/// amount of overlap so full acks are allowed to have no extra info and short acks
/// are allowed to have all the info
///
/// SeqNumber is the packet sequence number that all packets have been received until (excluding)
///
#[derive(Clone, PartialEq, Eq, Debug, Hash)]
pub(crate) enum Acknowledgement {
	Lite(SeqNumber),
	Small(SeqNumber, AckStatistics),
	Full(SeqNumber, AckStatistics, FullAckSeqNumber),
}

#[derive(Clone, Eq, PartialEq, Hash)]
pub(crate) struct CompressedLossList(Vec<u32>);

/// The socket type for a handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SocketType {
	/// A stream socket, 1 when serialized
	Stream = 1,

	/// A datagram socket, 2 when serialied
	Datagram = 2,
}

/// See <https://tools.ietf.org/html/draft-gg-udt-03#page-10>
///
/// More applicably,
///
/// Note: the client-server connection uses:
/// --> INDUCTION (empty)
/// <-- INDUCTION (cookie)
/// --> CONCLUSION (cookie)
/// <-- CONCLUSION (ok)
///
/// The rendezvous HSv4 (legacy):
/// --> WAVEAHAND (effective only if peer is also connecting)
/// <-- CONCLUSION (empty) (consider yourself connected upon reception)
/// --> AGREEMENT (sent as a response for conclusion, requires no response)
///
/// The rendezvous HSv5 (using SRT extensions):
/// --> WAVEAHAND (with cookie)
/// --- (selecting INITIATOR/RESPONDER by cookie contest - comparing one another's cookie)
/// <-- CONCLUSION (without extensions, if RESPONDER, with extensions, if INITIATOR)
/// --> CONCLUSION (with response extensions, if RESPONDER)
/// <-- AGREEMENT (sent exclusively by INITIATOR upon reception of CONCLUSIOn with response extensions)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShakeType {
	/// First handshake exchange in client-server connection
	Induction,

	/// A rendezvous connection, initial connect request, 0
	Waveahand,

	/// A rendezvous connection, response to initial connect request, -1
	/// Also a regular connection client response to the second handshake
	Conclusion,

	/// Final rendezvous check, -2
	Agreement,

	/// Reject
	Rejection(RejectReason),
}

/// Transport-level handshake refusal codes in the 1000–1999 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CoreRejectReason {
	/// A system operation failed.
	System = 1001,
	/// The peer refused the connection.
	Peer = 1002,
	/// Resource allocation failed.
	Resource = 1003,
	/// The handshake contained invalid data.
	Rogue = 1004,
	/// The listener's pending connection queue is full.
	Backlog = 1005,
	/// An internal protocol implementation error occurred.
	Ipe = 1006,
	/// The socket is closing.
	Close = 1007,
	/// The peer does not meet the minimum protocol version.
	Version = 1008,
	/// Rendezvous cookies collided.
	RdvCookie = 1009,
	/// The passphrase did not unlock the media keys.
	BadSecret = 1010,
	/// Encryption was required or unexpected, or the key was shorter than the listener's minimum.
	Unsecure = 1011,
	/// The endpoints disagree on message versus stream delivery.
	MessageApi = 1012,
	/// The congestion control modes are incompatible.
	Congestion = 1013,
	/// The packet filters are incompatible.
	Filter = 1014,
	/// The connection group settings are incompatible.
	Group = 1015,
	/// The handshake timed out.
	Timeout = 1016,
}

/// Application refusal codes in the 2000–2999 range.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServerRejectReason {
	/// The service gave no specific reason.
	Fallback = 2000,
	/// The service does not recognize a stream ID key.
	KeyNotSup = 2001,
	/// The requested file path is invalid or missing.
	Filepath = 2002,
	/// The requested virtual host is unknown.
	HostNotFound = 2003,
	/// The request has invalid syntax.
	BadRequest = 2400,
	/// Authentication failed.
	Unauthorized = 2401,
	/// The service is overloaded or the caller exhausted its quota.
	Overload = 2402,
	/// The caller lacks access to the resource.
	Forbidden = 2403,
	/// The requested resource was not found.
	Notfound = 2404,
	/// The requested access mode is unavailable for this resource.
	BadMode = 2405,
	/// The service cannot satisfy the requested parameters or format.
	Unacceptable = 2406,
	/// The resource cannot currently be modified.
	Conflict = 2409,
	/// The service does not support the requested media type.
	NotSupMedia = 2415,
	/// The resource is locked against all access.
	Locked = 2423,
	/// A required session disconnected.
	FailedDepend = 2424,
	/// An unexpected server error occurred.
	InternalServerError = 2500,
	/// The server recognizes the operation but does not implement it.
	Unimplemented = 2501,
	/// The gateway's upstream endpoint rejected the connection.
	Gateway = 2502,
	/// The service is temporarily unavailable.
	Down = 2503,
	/// The service does not support the requested SRT version.
	Version = 2505,
	/// The service lacks storage for the requested archive.
	NoRoom = 2507,
}

/// Handshake refusal code. Conversion rejects values below 1,000.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RejectReason {
	/// Recognized transport refusal.
	Core(CoreRejectReason),
	/// Unknown transport refusal, preserving the numeric code.
	CoreUnrecognized(i32),

	/// Recognized application refusal.
	Server(ServerRejectReason),
	/// Unknown application refusal, preserving the numeric code.
	ServerUnrecognized(i32),

	/// User-defined code of 3,000 or higher.
	User(i32),
}

impl HandshakeVsInfo {
	/// Get the UDT version
	pub(crate) fn version(&self) -> u32 {
		match self {
			HandshakeVsInfo::V4(_) => 4,
			HandshakeVsInfo::V5 { .. } => 5,
		}
	}
}

impl SocketType {
	/// Turns a u32 into a SocketType. If the u32 wasn't valid (only 1 and 2 are valid), than it returns Err(num)
	pub(crate) fn from_u16(num: u16) -> Result<SocketType, u16> {
		match num {
			1 => Ok(SocketType::Stream),
			2 => Ok(SocketType::Datagram),
			i => Err(i),
		}
	}
}

impl ControlPacket {
	pub(crate) fn parse(buf: &mut impl Buf, is_ipv6: bool) -> Result<ControlPacket, PacketParseError> {
		let len = buf.remaining();
		let parsed = if buf.chunk().len() == len {
			let parsed = crate::api::parse_control(buf.chunk())?;
			buf.advance(len);
			parsed
		} else {
			crate::api::parse_control(&buf.copy_to_bytes(len))?
		};
		control_from_api(parsed, is_ipv6)
	}

	pub(crate) fn serialize<T: BufMut>(&self, into: &mut T) {
		let bytes = crate::api::encode_control(control_to_api(self));
		into.put_slice(&bytes);
	}

	pub(crate) fn wire_size(&self) -> usize {
		// 20 bytes IPv4 + 8 bytes of UDP + 16 bytes SRT header.
		Self::HEADER_SIZE
			+ match &self.control_type {
				ControlTypes::Handshake(hs) => hs.serialized_size(),
				ControlTypes::Ack(ack) => ack.serialized_size(),
				ControlTypes::Nak(nak) => nak.0.len() * size_of::<u32>(),
				ControlTypes::DropRequest { .. } => Self::DROP_REQUEST_SIZE - Self::HEADER_SIZE,
				ControlTypes::Srt(srt) => usize::from(srt.size_words()) * size_of::<u32>(),
				ControlTypes::CongestionWarning
				| ControlTypes::Ack2(_)
				| ControlTypes::Shutdown
				| ControlTypes::KeepAlive
				| ControlTypes::PeerError(_) => 4,
			}
	}
}

impl Debug for ControlPacket {
	fn fmt(&self, f: &mut Formatter) -> Result<(), fmt::Error> {
		write!(
			f,
			"{{{:?} ts={:?} dst={:?}}}",
			self.control_type, self.timestamp, self.dest_sockid,
		)
	}
}

impl ControlTypes {
	pub(crate) fn new_drop_request(msg_to_drop: MsgNumber, drop_range: Range<SeqNumber>) -> Self {
		assert!(!drop_range.is_empty());
		Self::DropRequest {
			msg_to_drop,
			range: RangeInclusive::new(drop_range.start, drop_range.end - 1),
		}
	}
}

impl Debug for ControlTypes {
	fn fmt(&self, f: &mut Formatter) -> Result<(), fmt::Error> {
		match self {
			ControlTypes::Handshake(hs) => write!(f, "{hs:?}"),
			ControlTypes::KeepAlive => write!(f, "KeepAlive"),
			ControlTypes::Ack(aci) => write!(f, "{aci:?}"),
			ControlTypes::Nak(nak) => {
				write!(f, "Nak({nak:?})")
			}
			ControlTypes::CongestionWarning => write!(f, "CongestionWarning"),
			ControlTypes::Shutdown => write!(f, "Shutdown"),
			ControlTypes::Ack2(ackno) => write!(f, "Ack2({})", ackno.0),
			ControlTypes::DropRequest { msg_to_drop, range } => {
				write!(f, "DropReq(msg={msg_to_drop} {range:?})")
			}
			ControlTypes::PeerError(e) => write!(f, "PeerError({e})"),
			ControlTypes::Srt(srt) => write!(f, "{srt:?}"),
		}
	}
}

impl CompressedLossList {
	/// Join outgoing loss reports that are already in sequence order
	/// and fit in one negotiated segment. Never expand a loss range.
	pub(crate) fn append(&mut self, next: &Self, capacity: usize) -> bool {
		let Some(&last) = self.0.last() else { return false };
		let Some(&first) = next.0.first() else { return false };
		if !crate::api::can_append(self.0.len(), next.0.len(), capacity, last, first) {
			return false;
		}
		self.0.extend_from_slice(&next.0);
		true
	}

	pub(crate) fn try_from_iter(iter: impl Iterator<Item = SeqNumber>) -> Option<CompressedLossList> {
		let loss_list = compress_loss_list(iter).collect::<Vec<_>>();
		if loss_list.is_empty() {
			None
		} else {
			Some(CompressedLossList(loss_list))
		}
	}

	pub(crate) fn try_from_range(r: Range<SeqNumber>) -> Option<CompressedLossList> {
		let (first, last) = crate::api::encode_range(r.start.as_raw(), r.end.as_raw())?;
		Some(CompressedLossList(
			last.map_or_else(|| vec![first], |last| vec![first, last]),
		))
	}

	/// The loss list of consecutive `ranges`, each an entry or a two-entry range.
	pub(crate) fn try_from_ranges(ranges: impl IntoIterator<Item = Range<SeqNumber>>) -> Option<CompressedLossList> {
		let list: Vec<u32> = ranges
			.into_iter()
			.filter_map(Self::try_from_range)
			.flat_map(|range| range.0)
			.collect();
		(!list.is_empty()).then_some(CompressedLossList(list))
	}

	pub(crate) fn iter_compressed(&self) -> impl Iterator<Item = u32> + '_ {
		self.0.iter().copied()
	}

	/// The losses as inclusive `(first, last)` ranges, without expanding them.
	///
	/// A range whose last number is not after its first, or whose end is missing, counts
	/// as its first number alone.
	pub(crate) fn iter_ranges(&self) -> impl Iterator<Item = (SeqNumber, SeqNumber)> + '_ {
		let mut entries = self.0.as_slice();
		std::iter::from_fn(move || {
			let (used, first, last) = crate::api::loss_range(entries)?;
			entries = &entries[used..];
			Some((SeqNumber::new_truncate(first), SeqNumber::new_truncate(last)))
		})
	}
}

impl FromIterator<SeqNumber> for CompressedLossList {
	fn from_iter<T: IntoIterator<Item = SeqNumber>>(iter: T) -> Self {
		Self::try_from_iter(iter.into_iter()).unwrap()
	}
}

impl<'a> FromIterator<&'a SeqNumber> for CompressedLossList {
	fn from_iter<T: IntoIterator<Item = &'a SeqNumber>>(iter: T) -> Self {
		Self::try_from_iter(iter.into_iter().copied()).unwrap()
	}
}

impl From<Range<SeqNumber>> for CompressedLossList {
	fn from(range: Range<SeqNumber>) -> Self {
		Self::try_from_range(range).unwrap()
	}
}

impl Debug for CompressedLossList {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		for (first, last) in self.iter_ranges() {
			if first == last {
				write!(f, "{first},")?;
			} else {
				write!(f, "{first}..={last},")?;
			}
		}
		Ok(())
	}
}

impl FullAckSeqNumber {
	pub(crate) const INITIAL: FullAckSeqNumber = FullAckSeqNumber(1);

	pub(crate) fn new(raw: u32) -> Option<FullAckSeqNumber> {
		if raw == 0 { None } else { Some(FullAckSeqNumber(raw)) }
	}
}

impl From<FullAckSeqNumber> for u32 {
	fn from(u: FullAckSeqNumber) -> Self {
		u.0
	}
}

impl Add<u32> for FullAckSeqNumber {
	type Output = FullAckSeqNumber;

	fn add(self, rhs: u32) -> Self::Output {
		// Full ACK sequence numbers use 1..=u32::MAX; zero denotes a light ACK.
		Self(crate::api::ack_add(self.0, rhs))
	}
}

impl Sub<FullAckSeqNumber> for FullAckSeqNumber {
	type Output = usize;

	fn sub(self, rhs: FullAckSeqNumber) -> Self::Output {
		crate::api::ack_distance(self.0, rhs.0) as usize
	}
}

impl Acknowledgement {
	pub(crate) fn ack_number(&self) -> SeqNumber {
		match self {
			Acknowledgement::Lite(seq_number)
			| Acknowledgement::Small(seq_number, _)
			| Acknowledgement::Full(seq_number, _, _) => *seq_number,
		}
	}

	pub(crate) fn full_ack_seq_number(&self) -> Option<FullAckSeqNumber> {
		match self {
			Acknowledgement::Full(_, _, full_ack_seq_number) => Some(*full_ack_seq_number),
			Acknowledgement::Lite(_) | Acknowledgement::Small(_, _) => None,
		}
	}

	pub(crate) fn rtt(&self) -> Option<Rtt> {
		match self {
			Acknowledgement::Full(_, stats, _) | Acknowledgement::Small(_, stats) => Some(stats.rtt),
			Acknowledgement::Lite(_) => None,
		}
	}

	pub(crate) fn statistics(&self) -> Option<&AckStatistics> {
		match self {
			Acknowledgement::Small(_, stats) | Acknowledgement::Full(_, stats, _) => Some(stats),
			Acknowledgement::Lite(_) => None,
		}
	}

	fn serialized_size(&self) -> usize {
		size_of::<u32>() // ack number
            + self.statistics().map(AckStatistics::serialized_size).unwrap_or(0)
	}
}

impl Debug for HandshakeControlInfo {
	fn fmt(&self, f: &mut Formatter) -> Result<(), fmt::Error> {
		write!(f, "HS {:?} from={:?} {:?}", self.shake_type, self.socket_id, self.info)
	}
}

impl Debug for HandshakeVsInfo {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		match self {
			HandshakeVsInfo::V4(stype) => write!(f, "UDT: {stype:?}"),
			HandshakeVsInfo::V5(hs) => {
				write!(f, "SRT: crypto={:?}", hs.key_size)?;
				if let Some(pack) = &hs.ext_hs {
					write!(f, " hs={pack:?}")?;
				}
				if let Some(pack) = &hs.ext_km {
					write!(f, " km={pack:?}")?;
				}
				if let Some(sid) = &hs.sid {
					write!(f, " sid={sid:?}")?;
				}
				if let Some(unsupported) = &hs.unsupported {
					write!(f, " unsupported={unsupported:?}")?;
				}
				Ok(())
			}
		}
	}
}

impl TryFrom<i32> for ShakeType {
	/// Turns an i32 into a `ConnectionType`, returning Err(num) if no valid one was passed.
	type Error = i32;
	fn try_from(value: i32) -> Result<Self, Self::Error> {
		match value {
			1 => Ok(ShakeType::Induction),
			0 => Ok(ShakeType::Waveahand),
			-1 => Ok(ShakeType::Conclusion),
			-2 => Ok(ShakeType::Agreement),
			i if i < 1000 => Err(i), // not a basic type and not a rejection code
			i => Ok(ShakeType::Rejection(RejectReason::try_from(i).unwrap())), // unwrap is safe--will always be >= 1000
		}
	}
}

impl From<ShakeType> for i32 {
	fn from(st: ShakeType) -> i32 {
		match st {
			ShakeType::Induction => 1,
			ShakeType::Waveahand => 0,
			ShakeType::Conclusion => -1,
			ShakeType::Agreement => -2,
			ShakeType::Rejection(rej) => rej.into(),
		}
	}
}

/// Returns error if value < 1000
impl TryFrom<i32> for RejectReason {
	type Error = i32;
	fn try_from(value: i32) -> Result<Self, Self::Error> {
		match value {
			v if v < 1000 => Err(v),
			v if v < 2000 => Ok(match CoreRejectReason::try_from(v) {
				Ok(rr) => RejectReason::Core(rr),
				Err(rr) => RejectReason::CoreUnrecognized(rr),
			}),
			v if v < 3000 => Ok(match ServerRejectReason::try_from(v) {
				Ok(rr) => RejectReason::Server(rr),
				Err(rr) => RejectReason::ServerUnrecognized(rr),
			}),
			v => Ok(RejectReason::User(v)),
		}
	}
}

impl From<RejectReason> for i32 {
	fn from(rr: RejectReason) -> i32 {
		match rr {
			RejectReason::Core(c) => c.into(),
			RejectReason::CoreUnrecognized(c) => c,
			RejectReason::Server(s) => s.into(),
			RejectReason::ServerUnrecognized(s) => s,
			RejectReason::User(u) => u,
		}
	}
}

impl Display for RejectReason {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		match self {
			RejectReason::Core(c) => write!(f, "{c}"),
			RejectReason::CoreUnrecognized(c) => write!(f, "Unrecognized core error: {c}"),
			RejectReason::Server(s) => write!(f, "{s}"),
			RejectReason::ServerUnrecognized(s) => write!(f, "Unrecognized server error: {s}"),
			RejectReason::User(u) => write!(f, "User error: {u}"),
		}
	}
}

impl From<CoreRejectReason> for RejectReason {
	fn from(rr: CoreRejectReason) -> RejectReason {
		RejectReason::Core(rr)
	}
}

impl TryFrom<i32> for CoreRejectReason {
	type Error = i32;
	fn try_from(value: i32) -> Result<Self, Self::Error> {
		use CoreRejectReason::*;
		Ok(match value {
			1001 => System,
			1002 => Peer,
			1003 => Resource,
			1004 => Rogue,
			1005 => Backlog,
			1006 => Ipe,
			1007 => Close,
			1008 => Version,
			1009 => RdvCookie,
			1010 => BadSecret,
			1011 => Unsecure,
			1012 => MessageApi,
			1013 => Congestion,
			1014 => Filter,
			1015 => Group,
			1016 => Timeout,
			other => return Err(other),
		})
	}
}

impl From<CoreRejectReason> for i32 {
	fn from(rr: CoreRejectReason) -> i32 {
		rr as i32
	}
}

impl Display for CoreRejectReason {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		match self {
			CoreRejectReason::System => write!(f, "broken due to system function error"),
			CoreRejectReason::Peer => write!(f, "connection was rejected by peer"),
			CoreRejectReason::Resource => write!(f, "internal problem with resource allocation"),
			CoreRejectReason::Rogue => write!(f, "incorrect data in handshake messages"),
			CoreRejectReason::Backlog => write!(f, "listener's backlog exceeded"),
			CoreRejectReason::Ipe => write!(f, "internal program error"),
			CoreRejectReason::Close => write!(f, "socket is closing"),
			CoreRejectReason::Version => {
				write!(f, "peer is older version than agent's minimum set")
			}
			CoreRejectReason::RdvCookie => write!(f, "rendezvous cookie collision"),
			CoreRejectReason::BadSecret => write!(f, "wrong password"),
			CoreRejectReason::Unsecure => write!(f, "password required or unexpected, or key too short"),
			CoreRejectReason::MessageApi => write!(f, "streamapi/messageapi collision"),
			CoreRejectReason::Congestion => write!(f, "incompatible congestion-controller type"),
			CoreRejectReason::Filter => write!(f, "incompatible packet filter"),
			CoreRejectReason::Group => write!(f, "incompatible group"),
			CoreRejectReason::Timeout => write!(f, "connection timeout"),
		}
	}
}

impl From<ServerRejectReason> for RejectReason {
	fn from(rr: ServerRejectReason) -> RejectReason {
		RejectReason::Server(rr)
	}
}

impl TryFrom<i32> for ServerRejectReason {
	type Error = i32;
	fn try_from(value: i32) -> Result<Self, Self::Error> {
		Ok(match value {
			2000 => ServerRejectReason::Fallback,
			2001 => ServerRejectReason::KeyNotSup,
			2002 => ServerRejectReason::Filepath,
			2003 => ServerRejectReason::HostNotFound,
			2400 => ServerRejectReason::BadRequest,
			2401 => ServerRejectReason::Unauthorized,
			2402 => ServerRejectReason::Overload,
			2403 => ServerRejectReason::Forbidden,
			2404 => ServerRejectReason::Notfound,
			2405 => ServerRejectReason::BadMode,
			2406 => ServerRejectReason::Unacceptable,
			2409 => ServerRejectReason::Conflict,
			2415 => ServerRejectReason::NotSupMedia,
			2423 => ServerRejectReason::Locked,
			2424 => ServerRejectReason::FailedDepend,
			2500 => ServerRejectReason::InternalServerError,
			2501 => ServerRejectReason::Unimplemented,
			2502 => ServerRejectReason::Gateway,
			2503 => ServerRejectReason::Down,
			2505 => ServerRejectReason::Version,
			2507 => ServerRejectReason::NoRoom,
			unrecog => return Err(unrecog),
		})
	}
}

impl From<ServerRejectReason> for i32 {
	fn from(rr: ServerRejectReason) -> i32 {
		rr as i32
	}
}

impl Display for ServerRejectReason {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			ServerRejectReason::Fallback => write!(
				f,
				"the application wants to report some problem, but can't precisely specify it"
			),
			ServerRejectReason::KeyNotSup => write!(
				f,
				"The key used in the StreamID keyed string is not supported by the service"
			),
			ServerRejectReason::Filepath => write!(
				f,
				"The resource type designates a file and the path is either wrong syntax or not found"
			),
			ServerRejectReason::HostNotFound => {
				write!(f, "The `h` host specification was not recognized by the service")
			}
			ServerRejectReason::BadRequest => write!(
				f,
				"General syntax error in the SocketID specification (also a fallback code for undefined cases)"
			),
			ServerRejectReason::Unauthorized => write!(
				f,
				"Authentication failed, provided that the user was correctly identified and access to the required resource would be granted"
			),
			ServerRejectReason::Overload => write!(
				f,
				"The server is too heavily loaded, or you have exceeded credits for accessing the service and the resource"
			),
			ServerRejectReason::Forbidden => write!(f, "Access denied to the resource by any kind of reason"),
			ServerRejectReason::Notfound => write!(f, "Resource not found at this time"),
			ServerRejectReason::BadMode => write!(
				f,
				"The mode specified in `m` key in StreamID is not supported for this request"
			),
			ServerRejectReason::Unacceptable => write!(
				f,
				"The requested parameters specified in SocketID cannot be satisfied for the requested resource. Also when m=publish and the data format is not acceptable"
			),
			ServerRejectReason::Conflict => write!(
				f,
				"The resource being accessed is already locked for modification. This is in case of m=publish and the specified resource is currently read-only"
			),
			ServerRejectReason::NotSupMedia => write!(
				f,
				"The media type is not supported by the application. This is the `t` key that specifies the media type as stream, file and auth, possibly extended by the application"
			),
			ServerRejectReason::Locked => write!(f, "The resource being accessed is locked for any access"),
			ServerRejectReason::FailedDepend => write!(
				f,
				"The request failed because it specified a dependent session ID that has been disconnected"
			),
			ServerRejectReason::InternalServerError => write!(f, "Unexpected internal server error"),
			ServerRejectReason::Unimplemented => write!(
				f,
				"The request was recognized, but the current version doesn't support it (unimplemented)"
			),
			ServerRejectReason::Gateway => write!(
				f,
				"The server acts as a gateway and the target endpoint rejected the connection"
			),
			ServerRejectReason::Down => write!(
				f,
				"The service has been temporarily taken over by a stub reporting this error. The real service can be down for maintenance or crashed"
			),
			ServerRejectReason::Version => write!(
				f,
				"SRT version not supported. This might be either unsupported backward compatibility, or an upper value of a version"
			),
			ServerRejectReason::NoRoom => write!(
				f,
				"The data stream cannot be archived due to lacking storage space. This is in case when the request type was to send a file or the live stream to be archived"
			),
		}
	}
}

impl HandshakeControlInfo {
	/// The refusal, for `reason`, that answers in place of this response or to this request.
	///
	/// It carries no extensions, as libsrt's doesn't, so it holds no keys and nothing of a size the
	/// caller chose.
	pub(crate) fn into_rejection(mut self, reason: RejectReason) -> Self {
		self.shake_type = ShakeType::Rejection(reason);
		if let HandshakeVsInfo::V5(info) = &mut self.info {
			*info = HsV5Info::default();
		}
		self
	}

	fn serialized_size(&self) -> usize {
		// Eight words of version, flags, and the like, then the 16-byte peer address.
		const FIXED: usize = 8 * 4 + 16;
		let extensions = match &self.info {
			HandshakeVsInfo::V4(_) => 0,
			HandshakeVsInfo::V5(_) if self.shake_type == ShakeType::Induction => 0,
			HandshakeVsInfo::V5(info) => {
				let hs = info
					.ext_hs
					.as_ref()
					.map_or(0, |hs| 4 + usize::from(hs.size_words()) * 4);
				let km = info
					.ext_km
					.as_ref()
					.map_or(0, |km| 4 + usize::from(km.size_words()) * 4);
				let sid = info.sid.as_ref().map_or(0, |sid| 4 + sid.len().div_ceil(4) * 4);
				hs + km + sid
			}
		};
		FIXED + extensions
	}
}

impl AckStatistics {
	fn serialized_size(&self) -> usize {
		size_of::<u32>()
			* (3 + match self {
				Self {
					packet_receive_rate: None,
					..
				} => 0,
				Self {
					estimated_link_capacity: None,
					..
				} => 1,
				Self {
					data_receive_rate: None,
					..
				} => 2,
				_ => 3,
			})
	}
}

#[cfg(test)]
mod test;
