use crate::api::{Checkpoint, Decoder, EncodeError};

#[test]
fn decoder_matches_interpreter() {
	for line in include_str!("../../../mir/cases.txt").lines() {
		let mut fields = line.split_whitespace();
		assert_eq!(fields.next(), Some("range_cases"));
		let hex = fields.next().unwrap();
		let input = (0..hex.len())
			.step_by(2)
			.map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
			.collect::<Vec<_>>();
		let expected = fields.next().unwrap().parse::<u64>().unwrap();
		assert_eq!(crate::api::range_cases(&input), expected, "{line}");
	}
}

#[test]
fn interval_and_raw_bits_round_trip() {
	let mut buf = [0x55; 256];
	let mut encoder = Checkpoint::new(buf.len());
	let mut trace = Vec::new();
	for i in 1..=32u32 {
		encoder.encode(&mut buf, i, i + 1, 257);
		encoder.bit_logp(&mut buf, i % 4 == 0, i % 16 + 1);
		encoder.uint(&mut buf, i * 10_000, 1_000_000);
		encoder.bits(&mut buf, i, 6);
		trace.push((encoder.range(), encoder.tell(), encoder.tell_frac()));
	}
	encoder.finish(&mut buf).unwrap();
	let mut decoder = Decoder::new(&buf);
	for i in 1..=32u32 {
		let symbol = decoder.decode(257).unwrap();
		assert_eq!(symbol.index(), i);
		assert!(decoder.update(symbol, i, i + 1));
		assert_eq!(decoder.bit_logp(i % 16 + 1), i % 4 == 0);
		assert_eq!(decoder.uint(1_000_000), Some(i * 10_000));
		assert_eq!(decoder.bits(6), Some(i));
		assert_eq!(
			(decoder.range(), decoder.tell(), decoder.tell_frac()),
			trace[i as usize - 1]
		);
	}
}

#[test]
fn encoder_reports_the_first_error_on_finish() {
	let mut encoder = Checkpoint::new(0);
	encoder.uint(&mut [], 2, 2);
	encoder.bits(&mut [], 255, 8);
	assert!(encoder.finish(&mut []) == Err(EncodeError::InvalidState));

	let mut encoder = Checkpoint::new(0);
	encoder.bits(&mut [], 255, 8);
	assert!(encoder.finish(&mut []) == Err(EncodeError::BufferTooSmall));
}
