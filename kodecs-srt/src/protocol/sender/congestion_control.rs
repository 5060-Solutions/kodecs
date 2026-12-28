use std::time::Duration;

use crate::{
	Instant, api,
	instant::duration,
	options::{ByteCount, PacketCount, PacketSize},
};

/// Paces the sender at libsrt's default ceiling, one gigabit per second.
#[derive(Debug)]
pub(super) struct SenderCongestionControl(api::Input);

// https://datatracker.ietf.org/doc/html/draft-sharabayko-srt-00#section-5.1.2
impl SenderCongestionControl {
	pub(super) fn new() -> Self {
		Self(api::input())
	}

	/// Counts the application's media, giving a new period between packets every so often.
	pub(super) fn on_input(&mut self, now: Instant, packets: PacketCount, bytes: ByteCount) -> Option<Duration> {
		api::count(&mut self.0, now.nanos(), packets.0, bytes.0).map(duration)
	}

	pub(crate) fn period(size: PacketSize) -> Duration {
		duration(api::paced(size.0))
	}
}

#[cfg(test)]
mod test;
