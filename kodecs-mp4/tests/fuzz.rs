//! Stable replay for the nightly targets and the count/box amplification
//! cases from the fMP4 metadata pre-scanner.
#[expect(dead_code, reason = "tests/index.rs uses the rest")]
mod common;

use common::{Rng, random_file};
use kodecs_mp4::fuzz::{fmp4, fmp4_roundtrip, index, metadata, tables};

#[test]
fn corpus() {
	for data in [
		include_bytes!("data/h264.mp4").as_slice(),
		include_bytes!("data/esds.mp4").as_slice(),
		include_bytes!("data/flac.mp4").as_slice(),
		include_bytes!("data/faststart.mp4").as_slice(),
		include_bytes!("data/bframes.mp4").as_slice(),
		include_bytes!("data/hybrid.mp4").as_slice(),
		b"\0\0\0\0\xff\xff\xff\xff",
		b"\0\0\0\0roll\xff\xff\xff\xff",
		b"\0\0\0\0\x03\x80\x80\x80\x80\x00",
		b"\0\0\0\0\x03\x05\0\0\0\x03\0",
		b"\0\0\0\0\x03\x17\0\0\0\x04\x12\x40\x15\0\0\0\0\0\0\0\0\0\0\0\x14\x01\0\x7f\0",
		b"\0\0\x04\x04\0\0\0\x01",
		b"\0\0\0\x08wave",
	] {
		metadata(data);
		tables(data);
		index(data);
		fmp4(data);
		fmp4_roundtrip(data);
	}
	let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("fuzz/regressions");
	for (name, target) in [
		("mp4_metadata", metadata as fn(&[u8])),
		("mp4_tables", tables),
		("mp4_index", index),
		("fmp4_demux", fmp4),
		("fmp4_roundtrip", fmp4_roundtrip),
	] {
		let dir = root.join(name);
		if dir.try_exists().unwrap() {
			for file in std::fs::read_dir(dir).unwrap() {
				target(&std::fs::read(file.unwrap().path()).unwrap());
			}
		}
	}
}

#[test]
fn many_tiny_boxes_and_large_sample_counts() {
	const COUNT: u32 = 65536;
	let tiny = b"\0\0\0\x08free".repeat(usize::try_from(COUNT).unwrap());
	let mut table = vec![0; 4];
	table.extend_from_slice(&COUNT.to_be_bytes());
	table.extend_from_slice(&tiny);
	metadata(&table);
	let mut run = vec![0, 0, 2, 0];
	run.extend_from_slice(&COUNT.to_be_bytes());
	run.resize(8 + usize::try_from(COUNT).unwrap() * 4, 0);
	tables(&run);
	let mut entry = vec![0; 78];
	entry[7] = 1;
	entry.extend_from_slice(&(u32::try_from(tiny.len()).unwrap() + 8).to_be_bytes());
	entry.extend_from_slice(b"sv3d");
	entry.extend_from_slice(&tiny);
	for (kind, body) in [(b"meta", tiny), (b"avc1", entry), (b"trun", run), (b"stsd", table)] {
		let mut data = (u32::try_from(body.len()).unwrap() + 8).to_be_bytes().to_vec();
		data.extend_from_slice(kind);
		data.extend(body);
		metadata(&data);
	}
}

/// Counts, offsets, times and sizes past what the file or the arithmetic holds, anywhere in a file
/// whose other tables agree. `fuzz::index` checks that no sample leaves the file and that there are
/// no more of them than bytes.
#[test]
fn hostile_tables() {
	const WORDS: [u32; 8] = [0, 1, 2, 0x7fff_ffff, 0x8000_0000, 0xffff_fff0, 0xffff_ffff, 0x0100_0000];
	for seed in 1..=1_000 {
		let mut rng = Rng(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed));
		let (_, _, file) = random_file(&mut rng);
		let media = usize::try_from(u32::from_be_bytes(file[..4].try_into().unwrap())).unwrap();
		for _ in 0..8 {
			let mut file = file.clone();
			for _ in 0..=rng.below(3) {
				let at = media + usize::try_from(rng.below(u32::try_from(file.len() - media - 3).unwrap())).unwrap();
				let word = WORDS[usize::try_from(rng.below(8)).unwrap()];
				file[at..at + 4].copy_from_slice(&word.to_be_bytes());
			}
			index(&file);
			file.truncate(usize::try_from(rng.below(u32::try_from(file.len()).unwrap())).unwrap());
			index(&file);
		}
	}
}
