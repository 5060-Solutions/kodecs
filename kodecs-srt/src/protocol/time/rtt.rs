use std::time::Duration;

use crate::{api, packet::TimeSpan};

/// A round-trip time estimate. Both parts are never negative, whatever a peer reports.
#[derive(Debug, Eq, PartialEq, Clone, Copy, Hash)]
pub(crate) struct Rtt(pub(crate) api::Rtt);

impl Rtt {
	/// An estimate from its parts, or `None` if either is negative.
	pub(crate) fn new(mean: TimeSpan, variance: TimeSpan) -> Option<Self> {
		Some(Self(api::Rtt {
			mean: mean.as_micros().try_into().ok()?,
			variance: variance.as_micros().try_into().ok()?,
		}))
	}

	/// The estimate before any sample, from the handshake's `rtt`.
	pub(crate) fn initial(rtt: Duration) -> Self {
		Self(api::guess(rtt.as_nanos()))
	}

	pub(crate) fn mean(&self) -> TimeSpan {
		span(self.0.mean)
	}

	pub(crate) fn variance(&self) -> TimeSpan {
		span(self.0.variance)
	}

	pub(crate) fn mean_as_duration(&self) -> Duration {
		Duration::from_micros(self.0.mean.into())
	}
}

fn span(us: u32) -> TimeSpan {
	TimeSpan::from_micros(us.try_into().unwrap_or(i32::MAX))
}

/// A side's own RTT estimate: the handshake's guess until the first sample replaces it, as
/// libsrt's does. Folded in at an eighth, a sample would leave libsrt's 100 ms guess pacing the
/// NAKs for dozens of ACKs, past a live stream's latency.
#[derive(Debug, Eq, PartialEq, Clone, Copy, Hash)]
pub(crate) struct RttEstimate(api::Estimate);

impl RttEstimate {
	pub(crate) fn guessed(rtt: Rtt) -> Self {
		Self(api::Estimate {
			rtt: rtt.0,
			measured: false,
		})
	}

	pub(crate) fn rtt(&self) -> Rtt {
		Rtt(self.0.rtt)
	}

	/// Takes in a sample of so many microseconds.
	pub(crate) fn update(&mut self, sample: u32) {
		self.0 = api::measure(self.0, sample);
	}
}
