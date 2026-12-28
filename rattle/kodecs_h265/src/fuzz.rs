//! The fuzz target's body, which the tests also run over the fixtures.

use crate::{Nalu, Parser, Sps, Units, Vps};

/// The byte budget: larger than any NAL unit a fuzz input holds.
const MAX_BYTES: usize = 1 << 24;

/// A 1280x720 Main x265 encode's SPS, which has a VUI.
pub(crate) const SPS: &[u8] = &[
	0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x5d, 0xa0,
	0x02, 0x80, 0x80, 0x2d, 0x16, 0x59, 0x59, 0xa4, 0x93, 0x2b, 0xc0, 0x5a, 0x02, 0x00, 0x00, 0x03, 0x00, 0x02, 0x00,
	0x00, 0x03, 0x00, 0x3c, 0x10,
];

/// Parses every NAL unit of an Annex B stream, checking what the parses must agree on.
pub fn stream(data: &[u8]) {
	let mut parser = Parser::new(MAX_BYTES);
	// What an SPS parsed without its VUI holds in its place, whatever the stream says.
	let no_vui = Nalu::new(SPS, MAX_BYTES)
		.and_then(|sps| Sps::parse_without_vui(&sps))
		.expect("the SPS above parses")
		.vui_parameters;
	let mut units = Units::new(data);
	// The independent slice segment a dependent one inherits from.
	let mut independent = None;
	while let Ok(Some(nalu)) = units.next(MAX_BYTES) {
		match nalu.kind() {
			32 => {
				let _ = Vps::parse(&nalu);
				let _ = parser.parse_vps(&nalu);
			}
			33 => {
				let head = Sps::parse_without_vui(&nalu);
				if let Ok(sps) = Sps::parse(&nalu) {
					// Everything outside the VUI reads the same either way.
					let head = head.expect("an SPS that parses whole parses without its VUI");
					let without = Sps {
						vui_parameters_present_flag: false,
						vui_parameters: no_vui.clone(),
						..sps
					};
					assert_eq!(head, without);
				}
				let _ = parser.parse_sps(&nalu);
			}
			34 => {
				let _ = parser.parse_pps(&nalu);
			}
			_ if nalu.is_slice() => {
				let bits = 8 * nalu.data().len();
				let Ok(mut slice) = parser.parse_slice(&nalu) else {
					continue;
				};
				let header = &slice;
				assert!(
					(header.header_bit_size as usize) < bits,
					"slice data follows the header"
				);
				if !header.dependent_slice_segment_flag {
					independent = Some(slice);
				} else if let Some(header) = &independent {
					slice.inherit(header);
					assert_eq!(slice.type_, header.type_);
				}
			}
			_ => {}
		}
	}
}

#[cfg(test)]
mod tests {
	/// The fuzz body's checks hold over every fixture.
	#[test]
	fn fixtures() {
		for name in crate::tests::FIXTURES {
			super::stream(&crate::tests::fixture(name));
		}
	}

	/// Replays the inputs committed under `fuzz/regressions/h265/`, so a crash the fuzzer
	/// found stays fixed on the stable toolchain.
	#[test]
	fn regressions() {
		let dir =
			std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("fuzz/regressions/h265");
		// Skip only a missing directory, so an unreadable one fails instead of passing empty.
		if !dir.try_exists().expect("could not check the regression directory") {
			return;
		}
		for entry in std::fs::read_dir(&dir).expect("could not read the regression directory") {
			let path = entry.expect("could not read the regression directory").path();
			super::stream(&std::fs::read(&path).expect("could not read a regression input"));
		}
	}
}
