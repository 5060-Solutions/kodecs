//! Builds MP4 files box by box, independently of the crate's own writer, and random ones for the
//! property and differential tests.

/// The size of a sample unless a test says otherwise.
pub const SIZE: u32 = 10;

pub fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
	let size = u32::try_from(body.len() + 8).unwrap();
	[&size.to_be_bytes()[..], kind, body].concat()
}

pub fn words(values: &[u32]) -> Vec<u8> {
	values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A table box whose rows are words.
pub fn table<const N: usize>(kind: &[u8; 4], version: u32, rows: &[[u32; N]]) -> Vec<u8> {
	let count = u32::try_from(rows.len()).unwrap();
	boxed(
		kind,
		&[words(&[version << 24, count]), words(rows.as_flattened())].concat(),
	)
}

/// An `mdat` with room for this many samples.
pub fn mdat(samples: u32) -> Vec<u8> {
	boxed(b"mdat", &vec![0; usize::try_from(samples * SIZE).unwrap()])
}

/// An Opus sample entry with this pre-skip.
pub fn opus(pre_skip: u16) -> Vec<u8> {
	let mut entry = words(&[0, 1, 0, 0, 2 << 16 | 16, 0, 48_000 << 16]);
	let dops = [
		&[0, 2][..],
		&pre_skip.to_be_bytes(),
		&48_000u32.to_be_bytes(),
		&[0, 0, 0],
	]
	.concat();
	entry.extend(boxed(b"dOps", &dops));
	boxed(b"Opus", &entry)
}

/// An `avc1` sample entry, with the `avcC` of `h264.mp4`.
pub fn avc1() -> Vec<u8> {
	let file = include_bytes!("../data/h264.mp4");
	let at = file.windows(4).position(|w| w == b"avcC").unwrap() - 4;
	let size = usize::try_from(u32::from_be_bytes(file[at..at + 4].try_into().unwrap())).unwrap();
	let mut entry = vec![0; 78];
	entry[7] = 1;
	entry[24..28].copy_from_slice(&[0, 64, 0, 48]);
	entry.extend(&file[at..at + size]);
	boxed(b"avc1", &entry)
}

/// The rows of one track. Its times count 1000 ticks a second unless a test says otherwise.
#[derive(Clone, Debug)]
pub struct Track {
	pub id: u32,
	pub handler: [u8; 4],
	pub timescale: u32,
	pub entries: Vec<Vec<u8>>,
	/// Duration, media time and rate of each edit.
	pub edits: Option<Vec<(u64, i64, u32)>>,
	/// One size for a count of samples.
	pub constant: Option<(u32, u32)>,
	pub sizes: Vec<u32>,
	pub stts: Vec<[u32; 2]>,
	pub ctts: Option<(u32, Vec<[u32; 2]>)>,
	pub stsc: Vec<[u32; 3]>,
	pub chunks: Option<Vec<u64>>,
	pub is_wide: bool,
	pub stss: Option<Vec<u32>>,
	/// The data reference, which is this file by default.
	pub dref: Option<Vec<u8>>,
	/// More boxes for the `stbl`.
	pub extra: Vec<u8>,
}

impl Track {
	/// Opus samples of 100 ticks in one chunk, which an `mdat` at the start of the file holds.
	pub fn audio(count: u32) -> Self {
		Self {
			id: 1,
			handler: *b"soun",
			timescale: 1000,
			entries: vec![opus(0)],
			edits: None,
			constant: Some((SIZE, count)),
			sizes: Vec::new(),
			stts: vec![[count, 100]],
			ctts: None,
			stsc: vec![[1, count, 1]],
			chunks: Some(vec![8]),
			is_wide: false,
			stss: None,
			dref: Some(boxed(b"url ", &words(&[1]))),
			extra: Vec::new(),
		}
	}

	pub fn video(count: u32) -> Self {
		Self {
			handler: *b"vide",
			entries: vec![avc1()],
			..Self::audio(count)
		}
	}

	pub fn keyframes(mut self, numbers: &[u32]) -> Self {
		self.stss = Some(numbers.to_vec());
		self
	}

	/// Edits at the normal rate, each a duration and a media time, which is -1 for an empty one.
	pub fn edits(mut self, edits: &[(u64, i64)]) -> Self {
		self.edits = Some(
			edits
				.iter()
				.map(|&(duration, time)| (duration, time, 0x10000))
				.collect(),
		);
		self
	}

	/// One composition offset for each sample.
	pub fn compositions(mut self, version: u32, offsets: &[i32]) -> Self {
		self.ctts = Some((version, offsets.iter().map(|&it| [1, it.cast_unsigned()]).collect()));
		self
	}

	pub fn stbl(&self) -> Vec<u8> {
		let count = u32::try_from(self.entries.len()).unwrap();
		let mut out = boxed(b"stsd", &[words(&[0, count]), self.entries.concat()].concat());
		out.extend(table(b"stts", 0, &self.stts));
		if let Some((version, rows)) = &self.ctts {
			out.extend(table(b"ctts", *version, rows));
		}
		out.extend(table(b"stsc", 0, &self.stsc));
		if let Some((size, count)) = self.constant {
			out.extend(boxed(b"stsz", &words(&[0, size, count])));
		} else if !self.extra.windows(4).any(|w| w == b"stz2") {
			let count = u32::try_from(self.sizes.len()).unwrap();
			out.extend(boxed(b"stsz", &[words(&[0, 0, count]), words(&self.sizes)].concat()));
		}
		if let Some(chunks) = &self.chunks {
			let count = u32::try_from(chunks.len()).unwrap();
			let mut body = words(&[0, count]);
			for &at in chunks {
				match self.is_wide {
					true => body.extend(at.to_be_bytes()),
					false => body.extend(u32::try_from(at).unwrap().to_be_bytes()),
				}
			}
			out.extend(boxed(if self.is_wide { b"co64" } else { b"stco" }, &body));
		}
		if let Some(numbers) = &self.stss {
			out.extend(table(b"stss", 0, &numbers.iter().map(|&n| [n]).collect::<Vec<_>>()));
		}
		out.extend(&self.extra);
		out
	}

	pub fn trak(&self) -> Vec<u8> {
		let tkhd = [words(&[3, 0, 0, self.id, 0, 0]), vec![0; 60]].concat();
		let mdhd = words(&[0, 0, 0, self.timescale, 0, 0x55c4_0000]);
		let hdlr = [&words(&[0, 0])[..], &self.handler, &[0; 13]].concat();
		let dref = self.dref.as_ref().map(|entry| {
			let dref = boxed(b"dref", &[words(&[0, 1]), entry.clone()].concat());
			boxed(b"dinf", &dref)
		});
		let minf = [dref.unwrap_or_default(), boxed(b"stbl", &self.stbl())].concat();
		let mdia = [boxed(b"mdhd", &mdhd), boxed(b"hdlr", &hdlr), boxed(b"minf", &minf)].concat();
		let mut body = boxed(b"tkhd", &tkhd);
		if let Some(edits) = &self.edits {
			let mut elst = words(&[1 << 24, u32::try_from(edits.len()).unwrap()]);
			for (duration, time, rate) in edits {
				elst.extend(duration.to_be_bytes());
				elst.extend(time.to_be_bytes());
				elst.extend(rate.to_be_bytes());
			}
			body.extend(boxed(b"edts", &boxed(b"elst", &elst)));
		}
		body.extend(boxed(b"mdia", &mdia));
		boxed(b"trak", &body)
	}
}

/// A `moov`. Each `trex` is a track ID, description, duration, size and flags.
pub fn moov(timescale: u32, tracks: &[Track], trex: &[[u32; 5]]) -> Vec<u8> {
	let mut body = boxed(b"mvhd", &[words(&[0, 0, 0, timescale, 0]), vec![0; 80]].concat());
	for track in tracks {
		body.extend(track.trak());
	}
	if !trex.is_empty() {
		let boxes = trex
			.iter()
			.flat_map(|row| boxed(b"trex", &[words(&[0]), words(row)].concat()));
		body.extend(boxed(b"mvex", &boxes.collect::<Vec<_>>()));
	}
	boxed(b"moov", &body)
}

/// A small seeded generator, so that a failure repeats.
pub struct Rng(pub u64);

impl Rng {
	/// A number below `end`.
	pub fn below(&mut self, end: u32) -> u32 {
		self.0 ^= self.0 << 13;
		self.0 ^= self.0 >> 7;
		self.0 ^= self.0 << 17;
		u32::try_from((self.0 >> 16) % u64::from(end)).unwrap()
	}

	pub fn one_in(&mut self, n: u32) -> bool {
		self.below(n) == 0
	}
}

/// Rows of random run lengths over `values`, some of them empty.
fn runs(rng: &mut Rng, values: &[u32]) -> Vec<[u32; 2]> {
	let mut rows: Vec<[u32; 2]> = Vec::new();
	for &value in values {
		if rng.one_in(8) {
			rows.push([0, rng.below(500)]);
		}
		match rows.last_mut() {
			Some([count, last]) if *last == value && !rng.one_in(4) => *count += 1,
			_ => rows.push([1, value]),
		}
	}
	rows
}

/// A random track whose samples lie in an `mdat` with `room` bytes from `start`. Most are valid.
pub fn random_track(rng: &mut Rng, id: u32, start: u32, room: u32) -> Track {
	let is_video = !rng.one_in(3);
	let count = rng.below(40);
	let mut it = if is_video { Track::video(0) } else { Track::audio(0) };
	it.id = id;
	it.timescale = [1000, 600, 48_000, 90_000][usize::try_from(rng.below(4)).unwrap()];
	if !is_video {
		it.entries = vec![opus([0, 0, 312, 3840][usize::try_from(rng.below(4)).unwrap()] as u16)];
	}
	it.constant = None;
	it.sizes = (0..count)
		.map(|_| if rng.one_in(9) { 0 } else { 1 + rng.below(20) })
		.collect();
	if rng.one_in(4) {
		it.constant = Some((1 + rng.below(12), count));
		it.sizes = vec![it.constant.unwrap().0; usize::try_from(count).unwrap()];
	}
	let deltas: Vec<u32> = (0..count)
		.map(|_| [100, 100, 100, 40, 0][usize::try_from(rng.below(5)).unwrap()])
		.collect();
	it.stts = runs(rng, &deltas);
	if !rng.one_in(3) {
		let version = rng.below(2);
		// Offsets that reorder pictures, some of them before they decode.
		let offsets: Vec<u32> = (0..count + rng.below(2))
			.map(|_| (i32::try_from(rng.below(9)).unwrap() * 50 - if version == 1 { 150 } else { 0 }).cast_unsigned())
			.collect();
		it.ctts = Some((version, runs(rng, &offsets)));
	}
	if !rng.one_in(4) {
		it.stss = Some(
			(1..=count)
				.filter(|&n| (n == 1 && !rng.one_in(8)) || rng.one_in(6))
				.collect(),
		);
	}
	// Chunks of a few samples each, anywhere in the media.
	it.stsc.clear();
	let mut chunks = Vec::new();
	let mut left = &it.sizes[..];
	while !left.is_empty() {
		let each = (1 + usize::try_from(rng.below(7)).unwrap()).min(left.len());
		let (chunk, rest) = left.split_at(each);
		left = rest;
		let size: u32 = chunk.iter().sum();
		chunks.push(u64::from(start + rng.below(room.saturating_sub(size) + 1)));
		let each = u32::try_from(each).unwrap();
		if it.stsc.last().is_none_or(|row| row[1] != each) || rng.one_in(5) {
			it.stsc.push([u32::try_from(chunks.len()).unwrap(), each, rng.below(2)]);
		}
	}
	it.chunks = Some(chunks);
	it.is_wide = rng.one_in(3);
	if !rng.one_in(3) {
		let mut edits = Vec::new();
		if rng.one_in(3) {
			edits.push((u64::from(rng.below(900)), -1, 0x10000));
		}
		if !rng.one_in(12) {
			let duration = if rng.one_in(3) { 0 } else { u64::from(rng.below(3000)) };
			edits.push((
				duration,
				i64::from(rng.below(3000)),
				if rng.one_in(12) { 0x8000 } else { 0x10000 },
			));
		}
		if rng.one_in(10) {
			edits.push((100, 0, 0x10000));
		}
		it.edits = Some(edits);
	}
	it
}

/// A random file: one `mdat` or two, up to three tracks, and sometimes fragments.
pub fn random_file(rng: &mut Rng) -> (u32, Vec<Track>, Vec<u8>) {
	let room = 200 + rng.below(400);
	let mut file = boxed(b"mdat", &vec![0; usize::try_from(room).unwrap()]);
	let movie = [1000, 600, 7000, 0][usize::try_from(rng.below(4)).unwrap()];
	let tracks: Vec<Track> = (0..1 + rng.below(3))
		.map(|i| random_track(rng, i + 1, 8, room))
		.collect();
	file.extend(moov(movie, &tracks, &[]));
	(movie, tracks, file)
}
