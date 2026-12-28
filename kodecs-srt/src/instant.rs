use std::{fmt, ops::Sub, time::Duration};

const SECOND: u128 = 1_000_000_000;

/// A point in time measured from the driver's fixed monotonic origin.
// Nanoseconds, at most `Duration::MAX`, as the Rattle core counts time.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(u128);

impl Instant {
	/// The driver's origin.
	pub const ZERO: Self = Self(0);

	/// Constructs an instant from the time elapsed since the origin.
	pub const fn from_elapsed(elapsed: Duration) -> Self {
		Self(elapsed.as_nanos())
	}

	/// Returns the elapsed time to use when scheduling this instant on the driver's clock.
	pub const fn as_elapsed(self) -> Duration {
		duration(self.0)
	}

	/// Moves forward by a duration, saturating at the last representable instant.
	pub const fn saturating_add(self, duration: Duration) -> Self {
		Self::from_nanos(self.0 + duration.as_nanos())
	}

	/// Moves back by a duration, saturating at the origin.
	pub const fn saturating_sub(self, duration: Duration) -> Self {
		Self(self.0.saturating_sub(duration.as_nanos()))
	}

	/// Returns the time since an earlier instant, or zero if it is later.
	pub const fn saturating_duration_since(self, earlier: Self) -> Duration {
		duration(self.0.saturating_sub(earlier.0))
	}

	pub(crate) const fn nanos(self) -> u128 {
		self.0
	}

	/// The instant this long after the origin, or the last one.
	pub(crate) const fn from_nanos(nanos: u128) -> Self {
		const END: u128 = Duration::MAX.as_nanos();
		Self(if nanos < END { nanos } else { END })
	}
}

/// Nanoseconds as a duration, saturating at the longest one.
pub(crate) const fn duration(nanos: u128) -> Duration {
	// Most times fit 64 bits, whose division is far cheaper.
	if nanos <= u64::MAX as u128 {
		return Duration::from_nanos(nanos as u64);
	}
	if nanos >= Duration::MAX.as_nanos() {
		return Duration::MAX;
	}
	Duration::new((nanos / SECOND) as u64, (nanos % SECOND) as u32)
}

impl fmt::Debug for Instant {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		f.debug_tuple("Instant").field(&self.as_elapsed()).finish()
	}
}

impl Sub for Instant {
	type Output = Duration;

	fn sub(self, earlier: Self) -> Duration {
		self.saturating_duration_since(earlier)
	}
}
