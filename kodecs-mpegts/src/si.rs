//! Program-specific and service information.
use crate::Pid;
use crate::psi::checksum;
use crate::work::work;
use bytes::Bytes;
use std::time::Duration;
/// Standalone service information packet identifiers.
pub const SI_PIDS: &[Pid] = &[
	Pid(0x0010), // NIT (network description)
	Pid(0x0011), // SDT and BAT (service and bouquet description)
	Pid(0x0012), // EIT (event information: now/next and schedule)
	Pid(0x0014), // TDT and TOT (time and local-time offset)
];

/// The DVB maximum repetition interval for a known `table_id` (ETSI TS 101 211).
///
/// Export treats the interval as an upper bound and repeats at half of it, not at
/// the source's observed cadence, which is a property of that multiplexer's bitrate
/// shaping and means nothing downstream. `None` for a table we don't recognize;
/// export then falls back to its PSI cadence, so an unknown table degrades to a safe
/// (fast) rate rather than being dropped. Keyed by `table_id` rather than PID because that is the granularity the
/// spec defines: the EIT PID alone carries tables wanting 2s and 30s.
pub fn si_interval(table_id: u8) -> Option<Duration> {
	crate::engine::interval(table_id).map(Duration::from_secs)
}
/// A sub-table's identity within its `(PID, table_id)` entry: what a revised
/// generation replaces.
///
/// Generic section syntax carries `table_id_extension`; for two documented table
/// families that alone is ambiguous, so the spec-fixed scope bytes join the key
/// (see `scope`). A section with no long-form header has no extension, version,
/// or numbering, so its table is a single latest-value slot: each arrival replaces
/// the last. DVB's TDT and TOT are clocks, so keying by content would retain a
/// new entry on every tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Identity {
	/// A long-form sub-table: `table_id_extension` plus any table-specific scope.
	Sub {
		/// Table identifier extension.
		ext: u16,
		/// Network and transport identifiers where required.
		scope: u32,
	},
	/// A short-form or runt section: one slot for the whole table, latest wins.
	Table,
}

/// Compute a section's sub-table identity.
pub fn identity(section: &[u8]) -> Identity {
	match crate::engine::identity(section) {
		Some((ext, scope)) => Identity::Sub { ext, scope },
		None => Identity::Table,
	}
}

/// Whether the section has a complete long-form header (syntax indicator set and
/// the 8 header bytes present).
pub fn long_form(section: &[u8]) -> bool {
	crate::engine::identity(section).is_some()
}

/// Split a frame payload back into its individual sections (they are
/// self-delimiting via `section_length`). Stops at the first malformed or
/// truncated header.
#[expect(
	clippy::arithmetic_side_effects,
	clippy::indexing_slicing,
	reason = "each three-byte header and its 12-bit length are checked before splitting"
)]
pub fn split_sections(payload: &Bytes) -> Vec<Bytes> {
	let mut out = Vec::new();
	let mut off = 0;
	while payload.len() >= off + 3 {
		work(1);
		let Some(len) = crate::engine::section_size(&payload[off..]) else {
			break;
		};
		if payload.len() < off + len {
			break;
		}
		out.push(payload.slice(off..off + len));
		off += len;
	}
	out
}

/// Rebuild an SDT sub-table as one section listing only `service`, wherever its
/// entry sat among `sections`. The header (transport_stream_id, version_number,
/// original_network_id) is kept, the numbering reset to section 0 of 0, and the
/// length and CRC recomputed. `None` when no section lists the service.
#[expect(
	clippy::arithmetic_side_effects,
	clippy::indexing_slicing,
	reason = "the five-byte service header and its descriptor loop must fit before the CRC"
)]
pub fn sdt_service<'a>(sections: impl IntoIterator<Item = &'a Bytes>, service: u16) -> Option<Vec<u8>> {
	for section in sections {
		// The service loop runs from the 11-byte header to the CRC.
		let end = section.len().saturating_sub(4);
		let mut off = 11;
		while off + 5 <= end {
			work(1);
			let len = 5 + ((usize::from(section[off + 3] & 0x0f) << 8) | usize::from(section[off + 4]));
			if off + len > end {
				break;
			}
			if u16::from_be_bytes([section[off], section[off + 1]]) == service {
				let mut out = section[..11].to_vec();
				out.extend_from_slice(&section[off..off + len]);
				let section_length = out.len() - 3 + 4;
				out[1] = (out[1] & 0xf0) | (section_length >> 8) as u8;
				out[2] = section_length as u8;
				out[6] = 0;
				out[7] = 0;
				out.extend_from_slice(&checksum(&out).to_be_bytes());
				return Some(out);
			}
			off += len;
		}
	}
	None
}

/// One section-framed verbatim frame must be exactly one section: at least the
/// 3-byte header and a total length matching the declared section_length.
/// Structural only (no table semantics); the bytes are still carried verbatim.
pub fn is_complete_section(section: &[u8]) -> bool {
	crate::engine::section_size(section) == Some(section.len())
}

#[cfg(test)]
mod test;
