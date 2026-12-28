mod base;
mod rtt;
mod timer;

pub(crate) use base::*;
pub(crate) use rtt::*;
pub(crate) use timer::*;

use std::{fmt, time::Duration};

use crate::{Instant, api, instant::duration};

//   The recommended granularity of their periods is microseconds. The
//   system time is queried after each time bounded UDP receiving (there
//   will be additional necessary data processing time if a UDP packet is
//   received) to check if any of the ACK, NAK, or EXP event should be
//   triggered. The timeout value of UDP receiving should be at least SYN.
pub(crate) struct Timers {
	pub(crate) snd: api::Pacer,

	//   ACK is used to trigger an acknowledgement (ACK). Its period is set by
	//   the congestion control module. However, UDT will send an ACK no
	//   longer than every 0.01 second, even though the congestion control
	//   does not need timer-based ACK. Here, 0.01 second is defined as the
	//   SYN time, or synchronization time, and it affects many of the other
	//   timers used in UDT.
	pub(crate) full_ack: Timer,

	//   NAK is used to trigger a negative acknowledgement (NAK). Its period
	//   is dynamically updated to 4 * RTT_+ RTTVar + SYN, where RTTVar is the
	//   variance of RTT samples.
	pub(crate) nak: Timer,

	pub(crate) peer_idle: Timer,
}

impl Timers {
	pub(crate) const SYN: Duration = Duration::from_millis(10);
	/// The pacer's, which lets one live slot out at once.
	#[cfg(test)]
	pub(crate) const BURST: u32 = 6;

	pub(crate) fn new(now: Instant, peer_idle_timeout: Duration, rtt: &Rtt, period: Duration) -> Self {
		Self {
			snd: api::Pacer::new(now.nanos(), period.as_nanos()),
			full_ack: Timer::new(now, Self::SYN),
			nak: Timer::new(now, duration(api::nak_period(rtt.0))),
			peer_idle: Timer::new(now, peer_idle_timeout),
		}
	}

	pub(crate) fn advance_snd(&mut self, now: Instant, ready: u32) {
		self.snd.advance(now.nanos(), ready);
	}

	pub(crate) fn trim_snd(&mut self, ready: u32) {
		self.snd.trim(ready);
	}

	pub(crate) fn can_send(&self) -> bool {
		self.snd.can_send()
	}

	pub(crate) fn sent(&mut self) {
		self.snd.sent();
	}

	#[cfg(test)]
	pub(crate) fn next_full_ack(&self) -> Instant {
		self.full_ack.next_instant()
	}

	#[cfg(test)]
	pub(crate) fn next_nak(&self) -> Instant {
		self.nak.next_instant()
	}

	#[cfg(test)]
	pub(crate) fn check_full_ack(&mut self, now: Instant) -> Option<u32> {
		self.full_ack.check_expired(now)
	}

	#[cfg(test)]
	pub(crate) fn check_nak(&mut self, now: Instant) -> Option<u32> {
		self.nak.check_expired(now)
	}

	#[cfg(test)]
	pub(crate) fn peer_idle_expired(&self, now: Instant) -> bool {
		now >= self.peer_idle.next_instant()
	}

	pub(crate) fn update_snd_period(&mut self, period: Duration) {
		self.snd.set_period(period.as_nanos());
	}

	pub(crate) fn update_rtt(&mut self, rtt: &Rtt) {
		self.nak.set_period(duration(api::nak_period(rtt.0)));
	}

	pub(crate) fn peer_received(&mut self, now: Instant) {
		self.peer_idle.reset(now);
	}
}

impl fmt::Debug for Timers {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_struct("Timers")
			.field("can_send", &self.can_send())
			.field("full_ack", &self.full_ack)
			.field("nak", &self.nak)
			.field("peer_idle", &self.peer_idle)
			.finish()
	}
}

#[cfg(test)]
mod test;
