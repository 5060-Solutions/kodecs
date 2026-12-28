use crate::{Instant, api, packet::TimeStamp};

/// Corresponding points on the local and peer clocks.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) struct TimeBase(pub(crate) api::Base);

impl TimeBase {
	pub(crate) fn new(start_time: Instant) -> Self {
		Self::at(start_time, TimeStamp::MIN)
	}

	/// The clock that reads `ts` at `now`.
	pub(crate) fn at(now: Instant, ts: TimeStamp) -> Self {
		Self(api::Base {
			at: now.nanos(),
			stamp: ts.as_micros(),
		})
	}

	pub(crate) fn timestamp_from(&self, instant: Instant) -> TimeStamp {
		TimeStamp::from_micros(api::stamp(self.0, instant.nanos()))
	}
}

#[cfg(test)]
mod test;
