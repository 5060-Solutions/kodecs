use std::{cmp::Ordering, fmt};

/// SRT version packed as `0x00MMmmpp` (major, minor, patch).
#[derive(PartialEq, Eq, Clone, Copy)]
pub(crate) struct SrtVersion {
	/// Major version byte.
	pub(crate) major: u8,
	/// Minor version byte.
	pub(crate) minor: u8,
	/// Patch version byte.
	pub(crate) patch: u8,
}

impl SrtVersion {
	/// SRT version advertised by this implementation.
	pub(crate) const CURRENT: SrtVersion = SrtVersion {
		major: 1,
		minor: 3,
		patch: 1,
	};

	/// Parse from an u32
	pub(crate) fn parse(from: u32) -> SrtVersion {
		let (major, minor, patch) = crate::api::version_bytes(from);
		SrtVersion { major, minor, patch }
	}

	/// Convert to an u32
	pub(crate) fn to_u32(self) -> u32 {
		crate::api::version(self.major, self.minor, self.patch)
	}
}

impl PartialOrd for SrtVersion {
	fn partial_cmp(&self, other: &SrtVersion) -> Option<Ordering> {
		Some(self.cmp(other))
	}
}

impl Ord for SrtVersion {
	fn cmp(&self, other: &SrtVersion) -> Ordering {
		self.to_u32().cmp(&other.to_u32())
	}
}

impl fmt::Display for SrtVersion {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
	}
}

impl fmt::Debug for SrtVersion {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		write!(f, "{self}")
	}
}

#[cfg(test)]
mod test;
