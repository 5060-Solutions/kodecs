use super::session::{MILESTONES, Milestone, client, run, scripted};
use super::*;
use std::collections::BTreeSet;

/// Every seed decodes, so the fuzzer starts past the first marker, and every connection whose
/// request is accepted reaches playing or publishing.
#[test]
fn seeds_are_accepted() {
	for (index, seed) in seeds().iter().enumerate() {
		match seed.target {
			// Modes 0 through 2 accept every request.
			"session" if seed.data[0] < 3 => {
				let mut reached = BTreeSet::new();
				assert!(run(&seed.data, &mut reached), "seed {index} failed");
				assert!(reached.contains(&Milestone::Streaming), "seed {index} stopped short");
			}
			// The scripted seeds that answer otherwise; see the test below.
			"session" => {}
			target => {
				let (_, body) = TARGETS
					.iter()
					.find(|(name, _)| *name == target)
					.unwrap_or_else(|| panic!("seed {index} names unknown target {target}"));
				assert!(body(&seed.data), "seed {index} for {target} refused");
			}
		}
	}
}

/// The scripted session seeds reach every path the target answers between them, so the fuzzer
/// starts from each.
#[test]
fn scripted_seeds_reach_every_milestone() {
	let mut reached = BTreeSet::new();
	for (index, seed) in scripted().iter().enumerate() {
		assert!(run(&seed.data, &mut reached), "scripted seed {index} failed");
	}
	for milestone in MILESTONES {
		assert!(reached.contains(&milestone), "no scripted seed reached {milestone:?}");
	}
}

/// A server echoes these numbers, and a NaN does not equal itself.
#[test]
fn nan_splits_alike() {
	for name in [&b"connect\0"[..], b"createStream\0", b"objectEncoding\0"] {
		let mut input = client(true);
		let marker = input.windows(name.len()).position(|window| window == name).unwrap();
		let number = marker + name.len();
		input[number..number + 8].fill(0xff);
		let data = [&[0, 1], &input[..]].concat();
		assert!(run(&data, &mut BTreeSet::new()));
	}
}

/// Replay the inputs committed under `fuzz/regressions/`, so a bug the fuzzer found stays
/// fixed on the stable toolchain, in the suite CI already runs.
#[test]
fn regressions() {
	let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"))
		.join("fuzz/regressions");

	for (name, target) in TARGETS {
		// A target nothing has failed for yet has no directory; `fuzz/README.md` says what to
		// drop in here when something does.
		let dir = root.join(name);
		// Skip only a missing directory, so an unreadable one fails instead of passing empty.
		if !dir.try_exists().expect("could not check the regression directory") {
			continue;
		}
		let entries = std::fs::read_dir(&dir).expect("could not read the regression directory");
		for entry in entries {
			let path = entry.expect("could not read the regression directory").path();
			let data = std::fs::read(&path).expect("could not read a regression input");
			target(&data);
		}
	}
}

/// Replay unique Rattle parity captures with whole and split reads.
#[test]
fn parity_captures_accept_whole_and_split_reads() {
	for (index, (_, capture)) in CAPTURES.iter().enumerate() {
		let mut input = vec![1, 0];
		input.extend_from_slice(&capture[1 + 2 * 1536..]);
		let whole = crate::api::chunks(&input[1..]);
		for split in [0, 1] {
			input[1] = split;
			assert_eq!(crate::api::chunks(&input[1..]).bytes(), whole.bytes());
			assert!(rtmp_chunk(&input), "capture {index}, split {split}");
		}
	}
}

/// The Rattle parity edge vectors exercise the assembly budget, abort reclamation,
/// and inconsistent continuation headers that random inputs rarely reach.
#[test]
fn parity_chunk_edges_preserve_limits_and_headers() {
	let edges = parity_chunk_edges();
	// Four longest messages fit. Aborting one frees exactly one slot.
	// A type 1 continuation must preserve both length and kind.
	let expected = [true, false, true, false, true, false, false, false];
	for (index, edge) in edges.into_iter().enumerate() {
		for split in [0, 1] {
			let mut input = vec![1, split];
			input.extend_from_slice(&edge);
			assert_eq!(rtmp_chunk(&input), expected[index], "edge {index}, split {split}");
			let trace = crate::api::chunks(&input[1..]);
			let suffix = match index {
				0 | 2 => &[1, 0, 0, 0][..],              // one-byte chunks
				1 | 3 => &[202, 205],                    // assembly limit, then poisoned
				4 => &[3, 0, 0, 0, 1, 2, 3, 1, 0, 0, 0], // payload and chunk size
				_ => &[204, 3, 0, 0, 0, 205],            // inconsistent on stream 3, then poisoned
			};
			assert!(trace.bytes().ends_with(suffix), "edge {index}, split {split}");
		}
	}
}

fn parity_chunk_edges() -> Vec<Vec<u8>> {
	const LONGEST: u32 = 0xff_ffff;
	fn full(csid: u8, length: u32, kind: u8, data: &[u8]) -> Vec<u8> {
		let length = length.to_be_bytes();
		[
			&[csid, 0, 0, 0, length[1], length[2], length[3], kind, 1, 0, 0, 0][..],
			data,
		]
		.concat()
	}
	let start = full(2, 4, 1, &1_u32.to_be_bytes());
	let open =
		|csids: std::ops::Range<u8>| -> Vec<u8> { csids.flat_map(|csid| full(csid, LONGEST, 9, &[csid])).collect() };
	let abort = [&full(2, 4, 2, &[0])[..], &[0xc2, 0, 0xc2, 0, 0xc2, 3]].concat();
	let short = full(3, 3, 9, &[1]);
	vec![
		[&start[..], &open(3..7)].concat(),
		[&start[..], &open(3..8)].concat(),
		[&start[..], &open(3..7), &abort, &open(7..8)].concat(),
		[&start[..], &open(3..7), &abort, &open(7..9)].concat(),
		[&start[..], &short, &[0x43, 0, 0, 0, 0, 0, 3, 9, 2, 0xc3, 3]].concat(),
		[&start[..], &short, &[0x43, 0, 0, 0, 0, 0, 2, 9, 2]].concat(),
		[&start[..], &short, &[0x43, 0, 0, 0, 0, 0, 4, 9, 2]].concat(),
		[&start[..], &short, &[0x43, 0, 0, 0, 0, 0, 3, 8, 2]].concat(),
	]
}
