//! Run with swole sim --report report.json -- -p kodecs-aac-harness --bench decode.
#![forbid(unsafe_code)]

use kodecs_aac::{Decoder, parse_adts};
use swole::bench;

const ADTS: &[u8] = include_bytes!("../../kodecs-aac/tests/data/tones.aac");

struct Input {
	decoder: Decoder,
	samples: [f32; 2048],
	planar: bool,
}

fn setup(planar: bool) -> Input {
	Input {
		decoder: Decoder::from_adts(ADTS).unwrap(),
		samples: [0.0; 2048],
		planar,
	}
}

#[bench(args = [true, false], setup = setup)]
fn decode(input: &mut Input) -> f32 {
	let mut data = ADTS;
	while !data.is_empty() {
		let frame = usize::from(parse_adts(data).unwrap().frame_bytes);
		let (packet, rest) = data.split_at(frame);
		if input.planar {
			let (l, r) = input.samples.split_at_mut(1024);
			input.decoder.decode_planar(packet, &mut [l, r]).unwrap();
		} else {
			input.decoder.decode_interleaved(packet, &mut input.samples).unwrap();
		}
		data = rest;
	}
	input.samples[0]
}

fn main() {
	swole::main();
}
