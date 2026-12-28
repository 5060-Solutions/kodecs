use std::{
	fmt::{self, Formatter},
	time::Duration,
};

use bitflags::bitflags;

use crate::{options::SrtVersion, packet::PacketParseError};

/// The SRT-specific control packets this crate speaks, carried as `ControlTypes::Srt` or as
/// handshake extensions.
///
/// Congestion (6), filter (7), and group (8) extensions are not represented: a handshake
/// carrying one is refused (see `HsV5Info::unsupported`), and a standalone one fails to parse.
#[derive(Clone, Eq, PartialEq)]
pub(crate) enum SrtControlPacket {
	/// SRT handshake reject
	/// ID = 0
	Reject,

	/// SRT handshake request
	/// ID = 1
	HandshakeRequest(SrtHandshake),

	/// SRT handshake response
	/// ID = 2
	HandshakeResponse(SrtHandshake),

	/// Key material request: the sender's stream keys, at the handshake or a key refresh.
	/// ID = 3
	KeyRefreshRequest(Box<KeyingMaterialMessage>),

	/// Key material response: the request echoed back once its keys unwrapped.
	/// ID = 4
	KeyRefreshResponse(Box<KeyingMaterialMessage>),

	/// Stream identifier
	/// ID = 5
	StreamId(String),
}

/// The SRT handshake object
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(crate) struct SrtHandshake {
	/// The SRT version
	/// Serialized just as the u32 that SrtVersion serialized to
	pub version: SrtVersion,

	/// SRT connection init flags
	pub flags: SrtShakeFlags,

	/// The peer's TSBPD latency (latency to send at)
	/// This is serialized as the upper 16 bits of the third 32-bit word
	/// source: <https://github.com/Haivision/srt/blob/4f7f2beb2e1e306111b9b11402049a90cb6d3787/srtcore/core.cpp#L1341-L1353>
	pub send_latency: Duration,

	/// The TSBPD latency (latency to recv at)
	/// This is serialized as the lower 16 bits of the third 32-bit word
	/// see csrtcc.cpp:132 in the reference implementation
	pub recv_latency: Duration,
}

bitflags! {
	#[derive(Copy, Clone, Debug, Eq, PartialEq)]
	pub struct SrtShakeFlags: u32 {
		/// Timestamp-based Packet delivery real-time data sender
		const TSBPDSND = 0x1;

		/// Timestamp-based Packet delivery real-time data receiver
		const TSBPDRCV = 0x2;

		/// HaiCrypt AES-128/192/256-CTR
		/// also represents if it supports the encryption flags in the data packet
		const HAICRYPT = 0x4;

		/// Drop real-time data packets too late to be processed in time
		const TLPKTDROP = 0x8;

		/// Periodic NAK report
		const NAKREPORT = 0x10;

		/// One bit in payload packet msgno is "retransmitted" flag
		const REXMITFLG = 0x20;

		/// This entity supports stream ID packets
		const STREAM = 0x40;

		const PACKET_FILTER = 0x80;

		// currently implemented flags
		const SUPPORTED = Self::TSBPDSND.bits() | Self::TSBPDRCV.bits() | Self::HAICRYPT.bits() | Self::NAKREPORT.bits() | Self::REXMITFLG.bits();
	}
}

/// A keying material message (KMmsg): the stream encryption keys, wrapped under a key derived
/// from the passphrase and the salt.
#[derive(Clone, Eq, PartialEq, Hash)]
pub(crate) struct KeyingMaterialMessage {
	pub pt: PacketType,
	/// The keys `wrapped_keys` holds, never empty.
	pub key_flags: KeyFlags,
	pub keki: u32,
	pub cipher: CipherType,
	pub auth: Auth,
	/// 16 bytes once parsed.
	pub salt: Vec<u8>,
	/// One 16, 24, or 32-byte key per flag, wrapped (RFC 3394) into 8 more bytes.
	pub wrapped_keys: Vec<u8>,
}

impl fmt::Debug for KeyingMaterialMessage {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		f.debug_struct("KeyingMaterialMessage")
			.field("pt", &self.pt)
			.field("key_flags", &self.key_flags)
			.field("keki", &self.keki)
			.field("cipher", &self.cipher)
			.field("auth", &self.auth)
			.finish()
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum Auth {
	None = 0,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum PacketType {
	/// Media Stream Message (MSmsg)
	MediaStream = 1,
	/// Keying Material Message (KMmsg)
	KeyingMaterial = 2,
}

impl TryFrom<u8> for PacketType {
	type Error = PacketParseError;
	fn try_from(value: u8) -> Result<Self, Self::Error> {
		match value {
			1 => Ok(PacketType::MediaStream),
			2 => Ok(PacketType::KeyingMaterial),
			err => Err(PacketParseError::BadKeyPacketType(err)),
		}
	}
}

bitflags! {
	#[derive(Clone, Copy, Eq, PartialEq, Debug, Hash)]
	pub struct KeyFlags : u8 {
		const EVEN = 0b01;
		const ODD = 0b10;
	}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(crate) enum CipherType {
	None = 0,
	Ecb = 1,
	Ctr = 2,
	Cbc = 3,
}

impl TryFrom<u8> for CipherType {
	type Error = PacketParseError;
	fn try_from(value: u8) -> Result<Self, Self::Error> {
		match value {
			0 => Ok(CipherType::None),
			1 => Ok(CipherType::Ecb),
			2 => Ok(CipherType::Ctr),
			3 => Ok(CipherType::Cbc),
			e => Err(PacketParseError::BadCipherKind(e)),
		}
	}
}

impl KeyingMaterialMessage {
	pub(crate) fn key_len(&self) -> usize {
		crate::api::key_len(self.key_flags.bits(), self.wrapped_keys.len())
	}

	#[cfg(test)]
	pub(crate) fn parse(buf: &mut &[u8]) -> Result<Self, PacketParseError> {
		crate::api::material(buf)?.try_into()
	}

	fn size_words(&self) -> u16 {
		4 + crate::api::words(self.salt.len()) + crate::api::words(self.wrapped_keys.len())
	}
}

impl TryFrom<crate::api::Material> for KeyingMaterialMessage {
	type Error = PacketParseError;

	fn try_from(km: crate::api::Material) -> Result<Self, Self::Error> {
		Ok(Self {
			pt: km.packet.try_into()?,
			key_flags: KeyFlags::from_bits(km.flags).ok_or(PacketParseError::BadSrtExtensionMessage)?,
			keki: km.keki,
			cipher: km.cipher.try_into()?,
			auth: Auth::None,
			salt: km.salt,
			wrapped_keys: km.wrapped,
		})
	}
}

impl TryFrom<crate::api::Extension> for SrtControlPacket {
	type Error = PacketParseError;

	fn try_from(ext: crate::api::Extension) -> Result<Self, Self::Error> {
		use crate::api::Extension;
		Ok(match ext {
			Extension::Reject => Self::Reject,
			Extension::Handshake(reply, version, flags, send, receive) => {
				let hs = SrtHandshake {
					version: SrtVersion::parse(version),
					flags: SrtShakeFlags::from_bits_truncate(flags),
					send_latency: Duration::from_millis(send.into()),
					recv_latency: Duration::from_millis(receive.into()),
				};
				if reply {
					Self::HandshakeResponse(hs)
				} else {
					Self::HandshakeRequest(hs)
				}
			}
			Extension::Key(reply, material) => {
				let km = Box::new(material.try_into()?);
				if reply {
					Self::KeyRefreshResponse(km)
				} else {
					Self::KeyRefreshRequest(km)
				}
			}
			Extension::Sid(bytes) => {
				Self::StreamId(String::from_utf8(bytes).map_err(|_| PacketParseError::StreamTypeNotUtf8)?)
			}
		})
	}
}

impl From<&SrtControlPacket> for crate::api::Extension {
	fn from(ext: &SrtControlPacket) -> Self {
		use SrtControlPacket::*;
		match ext {
			Reject => Self::Reject,
			HandshakeRequest(hs) | HandshakeResponse(hs) => Self::Handshake(
				matches!(ext, HandshakeResponse(_)),
				hs.version.to_u32(),
				hs.flags.bits(),
				hs.send_latency.as_millis() as u16,
				hs.recv_latency.as_millis() as u16,
			),
			KeyRefreshRequest(km) | KeyRefreshResponse(km) => Self::Key(
				matches!(ext, KeyRefreshResponse(_)),
				crate::api::Material {
					packet: km.pt as u8,
					flags: km.key_flags.bits(),
					keki: km.keki,
					cipher: km.cipher as u8,
					salt: km.salt.clone(),
					wrapped: km.wrapped_keys.clone(),
				},
			),
			StreamId(sid) => Self::Sid(sid.as_bytes().to_vec()),
		}
	}
}

impl SrtControlPacket {
	// size in 32-bit words
	pub(crate) fn size_words(&self) -> u16 {
		use self::SrtControlPacket::*;

		match self {
			Reject => 0,
			// 3 32-bit words, version, flags, latency
			HandshakeRequest(_) | HandshakeResponse(_) => 3,
			KeyRefreshRequest(k) | KeyRefreshResponse(k) => k.size_words(),
			// Round up to the nearest word. A stream id is at most 512 bytes (`StreamId`), so
			// this fits.
			StreamId(str) => crate::api::words(str.len()),
		}
	}
}

impl fmt::Debug for SrtControlPacket {
	fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
		match self {
			SrtControlPacket::Reject => write!(f, "reject"),
			SrtControlPacket::HandshakeRequest(req) => write!(f, "hsreq={req:?}"),
			SrtControlPacket::HandshakeResponse(resp) => write!(f, "hsresp={resp:?}"),
			SrtControlPacket::KeyRefreshRequest(req) => write!(f, "kmreq={req:?}"),
			SrtControlPacket::KeyRefreshResponse(resp) => write!(f, "kmresp={resp:?}"),
			SrtControlPacket::StreamId(sid) => write!(f, "streamid={sid}"),
		}
	}
}

#[cfg(test)]
mod tests {
	use super::{SrtControlPacket, SrtHandshake, SrtShakeFlags};

	use crate::{options::*, packet::*};

	use std::{io::Cursor, time::Duration};

	#[test]
	fn deser_ser_shake() {
		let handshake = Packet::Control(ControlPacket {
			timestamp: TimeStamp::from_micros(123_141),
			dest_sockid: SocketId(123),
			control_type: ControlTypes::Srt(SrtControlPacket::HandshakeRequest(SrtHandshake {
				version: SrtVersion::CURRENT,
				flags: SrtShakeFlags::empty(),
				send_latency: Duration::from_millis(4000),
				recv_latency: Duration::from_millis(3000),
			})),
		});

		let mut buf = Vec::new();
		handshake.serialize(&mut buf);

		let deserialized = Packet::parse(&mut Cursor::new(buf), false).unwrap();

		assert_eq!(handshake, deserialized);
	}

	#[test]
	fn ser_deser_sid() {
		let sid = Packet::Control(ControlPacket {
			timestamp: TimeStamp::from_micros(123),
			dest_sockid: SocketId(1234),
			control_type: ControlTypes::Srt(SrtControlPacket::StreamId("Hellohelloheloo".into())),
		});

		let mut buf = Vec::new();
		sid.serialize(&mut buf);

		let deser = Packet::parse(&mut Cursor::new(buf), false).unwrap();

		assert_eq!(sid, deser);
	}
}
