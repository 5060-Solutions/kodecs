//! Tests for the translated Rattle wire core.

use crate::api::{amf0_cases, chunks_cases, handshake_cases, serializer_cases};

/// Compare the Rust translation with the answers proved and recorded by Rattle.
#[test]
fn translated_wire_cases_match_the_mir_records() {
	let mut compared = 0;
	for (line_number, line) in include_str!("../mir/cases.txt").lines().enumerate() {
		let fields: Vec<_> = line.split(' ').collect();
		let [name, hex, expected, ..] = fields.as_slice() else {
			panic!("unexpected record on line {}", line_number + 1);
		};
		let input: Vec<_> = (0..hex.len())
			.step_by(2)
			.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex case"))
			.collect();
		let actual = match *name {
			// The independent Rust oracle recorded just the decoded trace.
			"amf0" if fields.get(3) == Some(&"oracle") => crate::api::amf0(&input)
				.bytes()
				.iter()
				.fold(0xcbf2_9ce4_8422_2325u64, |hash, &byte| {
					(hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
				}),
			"amf0_cases" => amf0_cases(&input),
			"handshake_cases" => handshake_cases(&input),
			"chunks_cases" => chunks_cases(&input),
			"serializer_cases" => serializer_cases(&input),
			_ => panic!("unexpected case function on line {}", line_number + 1),
		};
		assert_eq!(
			actual,
			expected.parse::<u64>().expect("case answer"),
			"line {}",
			line_number + 1
		);
		compared += 1;
	}
	assert!(compared > 0, "missing translated wire cases");
}
