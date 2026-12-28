use std::{error::Error, fmt};

/// A datagram could not be decoded. Discard it and continue with the next datagram.
pub(crate) use crate::api::PacketParseError;

impl fmt::Display for PacketParseError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		<Self as fmt::Debug>::fmt(self, f)
	}
}
impl Error for PacketParseError {}
impl From<bytes::TryGetError> for PacketParseError {
	fn from(_: bytes::TryGetError) -> Self {
		PacketParseError::NotEnoughData
	}
}
