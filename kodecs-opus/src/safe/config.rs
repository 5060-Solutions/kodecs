//! Rust traits for the configuration types defined in config.rt.
use super::Error;
pub(super) use crate::api::{Bandwidth, Mode, SampleRate};
use std::cmp::Ordering;

impl TryFrom<u32> for SampleRate {
	type Error = Error;

	fn try_from(rate: u32) -> Result<Self, Error> {
		crate::api::sample_rate(rate).ok_or(Error::BadArg)
	}
}

impl PartialOrd for Bandwidth {
	fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

impl Ord for Bandwidth {
	fn cmp(&self, other: &Self) -> Ordering {
		(*self as u8).cmp(&(*other as u8))
	}
}
