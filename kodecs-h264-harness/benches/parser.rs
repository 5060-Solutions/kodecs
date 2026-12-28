//! `Parser` reading the slice header of an IDR picture coded as one slice, as a hardware decoder
//! or demuxer does for each key frame.
//!
//! Run with `just bench -- -p kodecs-h264-harness --bench parser`.

use std::fmt;
use std::sync::Arc;

use kodecs_h264::{
	Level, NaluHeader, NaluType, Parser, Pps, PpsBuilder, Profile, SliceHeader, SliceHeaderBuilder, SliceType, Sps,
	SpsBuilder, Unit, escape,
};
use swole::bench;

const IDR: NaluHeader = NaluHeader {
	ref_idc: 3,
	type_: NaluType::SliceIdr,
};

/// A picture size, with a typical size of its key frames in bytes.
#[derive(Clone, Copy)]
struct Idr {
	name: &'static str,
	width: u32,
	height: u32,
	level: Level,
	bytes: usize,
}

impl fmt::Display for Idr {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(self.name)
	}
}

const IDRS: [Idr; 2] = [
	Idr {
		name: "1080p",
		width: 1920,
		height: 1080,
		level: Level::L4_1,
		bytes: 200 << 10,
	},
	Idr {
		name: "4k",
		width: 3840,
		height: 2160,
		level: Level::L5_1,
		bytes: 1 << 20,
	},
];

/// A parser holding the picture's parameter sets, and its slice's NAL unit.
fn slice(idr: Idr) -> (Parser, Vec<u8>) {
	let sps = SpsBuilder::new(Profile::High, idr.level)
		.resolution(idr.width, idr.height)
		.build()
		.expect("an SPS");
	let pps = PpsBuilder::new(&sps).build().expect("a PPS");
	let mut sets = Vec::new();
	sps.write(3, &mut sets).expect("the SPS writes");
	pps.write(3, &mut sets).expect("the PPS writes");
	let mut parser = Parser::new(16 << 20);
	let mut stream = &sets[..];
	while parser.next(&mut stream).expect("the parameter sets parse").is_some() {}

	let mut nal = Vec::new();
	SliceHeaderBuilder::new(&sps, &pps, SliceType::I)
		.idr_pic_id(0)
		.build(IDR)
		.and_then(|header| header.write(IDR, &sps, &pps, &mut nal))
		.expect("the slice header writes");
	// The start code.
	nal.drain(..4);
	// Coded slice data is close to random bytes, which the parser never interprets.
	let mut seed = 0x9e37_79b9_7f4a_7c15u64;
	let mut data: Vec<u8> = (0..idr.bytes)
		.map(|_| {
			seed ^= seed << 13;
			seed ^= seed >> 7;
			seed ^= seed << 17;
			seed as u8
		})
		.collect();
	data.push(0x80);
	escape(&data, &mut nal);
	(parser, nal)
}

#[bench(args = IDRS, setup = slice, items = |_| 1)]
fn slice_header((parser, nal): &mut (Parser, Vec<u8>)) -> (SliceHeader, Arc<Sps>, Arc<Pps>) {
	match parser.parse(nal).expect("the slice header parses") {
		Unit::Slice { header, sps, pps, .. } => (header, sps, pps),
		other => panic!("expected a slice, got {other:?}"),
	}
}

fn main() {
	swole::main();
}
