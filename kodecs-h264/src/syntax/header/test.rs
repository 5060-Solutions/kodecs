use super::HeaderReader;
use crate::rng::Rng;
use crate::syntax::bits::{BitReader, Error, unescape, unescape_prefix};

/// Payload bytes, mostly the ones emulation prevention acts on.
fn payload(rng: &mut Rng) -> Vec<u8> {
	(0..rng.below(24))
		.map(|_| match rng.below(8) {
			0..=3 => 0,
			4 => 3,
			5 => rng.below(8) as u8,
			_ => rng.next() as u8,
		})
		.collect()
}

/// `payload` without what may follow its stop bit: zero bytes, and those escaped.
fn trimmed(mut payload: &[u8]) -> &[u8] {
	loop {
		payload = match payload {
			[rest @ .., 0, 0, 3] | [rest @ .., 0] => rest,
			_ => return payload,
		};
	}
}

/// Reads random syntax through both readers, which must agree up to and including the first
/// error, where `end` is what the RBSP reader's `Error::Eof` stands for.
fn compare(rng: &mut Rng, mut header: HeaderReader, mut whole: BitReader, end: Error) -> Option<Error> {
	loop {
		assert_eq!(header.position(), whole.position());
		if end == Error::Eof {
			assert_eq!(header.more_data(), whole.more_data());
		} else if whole.more_data() {
			assert!(header.more_data());
		}
		let (got, want) = match rng.below(4) {
			0 => {
				let n = rng.below(34) as u32;
				(header.read_bits(n).map(i64::from), whole.read_bits(n).map(i64::from))
			}
			1 => (header.read_ue().map(i64::from), whole.read_ue().map(i64::from)),
			2 => (header.read_se().map(i64::from), whole.read_se().map(i64::from)),
			_ => (header.flag().map(i64::from), whole.flag().map(i64::from)),
		};
		let want = want.map_err(|err| if err == Error::Eof { end } else { err });
		assert_eq!(got, want);
		if let Err(err) = got {
			return Some(err);
		}
		if end == Error::Eof && !whole.more_data() && rng.below(4) == 0 {
			return None;
		}
	}
}

/// Straight from the payload, the reader gives what unescaping all of it first would, up to the
/// first byte sequence 7.4.1 forbids, and refuses only the reads that need bits past it.
#[test]
fn matches_unescaping_first() {
	let mut rng = Rng::new(1);
	let (mut intact, mut damaged, mut golomb) = (0, 0, 0);
	for _ in 0..200_000 {
		let payload = payload(&mut rng);
		let syntax = trimmed(&payload);
		if let Ok(rbsp) = unescape(&payload, usize::MAX) {
			// Trimming before or after unescaping leaves the same RBSP.
			let end = rbsp.iter().rposition(|&b| b != 0).map_or(0, |last| last + 1);
			assert_eq!(unescape(syntax, usize::MAX).as_deref(), Ok(&rbsp[..end]));
		}
		if syntax.is_empty() {
			assert_eq!(HeaderReader::ebsp(&payload).unwrap_err(), Error::NoStopBit);
			continue;
		}
		let header = HeaderReader::ebsp(&payload).unwrap();
		let (rbsp, status) = unescape_prefix(syntax);
		let err = match status {
			Ok(()) => {
				intact += 1;
				compare(&mut rng, header, BitReader::rbsp(&rbsp).unwrap(), Error::Eof)
			}
			Err(_) => {
				damaged += 1;
				compare(&mut rng, header, BitReader::new(&rbsp).unwrap(), Error::Range)
			}
		};
		golomb += usize::from(err == Some(Error::Golomb));
	}
	assert!(
		intact > 10_000 && damaged > 10_000 && golomb > 1000,
		"{intact} intact, {damaged} damaged, {golomb} long codes"
	);
}

/// An RBSP reads as `BitReader` reads it: 0x000003 is data.
#[test]
fn rbsp_keeps_every_byte() {
	let mut rng = Rng::new(2);
	for _ in 0..50_000 {
		let rbsp = payload(&mut rng);
		let Some(last) = rbsp.iter().rposition(|&b| b != 0) else {
			assert_eq!(HeaderReader::rbsp(&rbsp).unwrap_err(), Error::NoStopBit);
			continue;
		};
		let header = HeaderReader::rbsp(&rbsp).unwrap();
		compare(&mut rng, header, BitReader::rbsp(&rbsp[..=last]).unwrap(), Error::Eof);
	}
}
