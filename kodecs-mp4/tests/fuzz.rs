//! Stable replay for both nightly targets and the count/box amplification
//! cases from the fMP4 metadata pre-scanner.
use kodecs_mp4::fuzz::{metadata, tables};

#[test]
fn corpus() {
	for data in [
		include_bytes!("data/h264.mp4").as_slice(),
		include_bytes!("data/esds.mp4").as_slice(),
		include_bytes!("data/flac.mp4").as_slice(),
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
	}
	let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("fuzz/regressions");
	for (name, target) in [("mp4_metadata", metadata as fn(&[u8])), ("mp4_tables", tables)] {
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
