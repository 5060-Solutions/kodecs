//! Synthetic access units for tests, fuzz seeds and benchmarks.
//! ISO/IEC 14496-3 tables 4.62–74 and 8.9–14, 24 kHz LC core.
#[derive(Default)]
struct Bits {
	bytes: Vec<u8>,
	used: usize,
}

impl Bits {
	fn put(&mut self, value: usize, width: usize) {
		assert!(value < 1 << width);
		for i in (0..width).rev() {
			if self.used.is_multiple_of(8) {
				self.bytes.push(0);
			}
			self.bytes[self.used / 8] |= ((value >> i) as u8 & 1) << (7 - self.used % 8);
			self.used += 1;
		}
	}

	fn counted(&mut self, bytes: &[u8], fill: bool) {
		let n = bytes.len();
		self.put(n.min(15), 4);
		if n >= 15 {
			self.put(n - 15 + usize::from(fill), 8);
		}
		for byte in bytes {
			self.put(usize::from(*byte), 8);
		}
	}

	fn channel(&mut self, gain: usize) {
		self.put(gain, 8);
		self.put(2, 11); // long, one band
		self.put(1, 4); // codebook 1
		self.put(1, 5);
		self.put(0, 1); // zero scale delta
		self.put(1, 1); // one pulse at line zero
		self.put(0, 13);
		self.put(4, 4);
		self.put(0, 3); // no TNS, no gain control, zero spectral quad
	}
}

pub fn stereo(wide: bool, border: Option<usize>) -> Vec<u8> {
	let mut ps = Bits::default();
	let bands = if wide { 34 } else { 20 };
	ps.put(2, 2); // EXTENSION_ID_PS
	ps.put(1, 1); // enable_ps_header
	for _ in 0..2 {
		ps.put(1, 1);
		ps.put(if wide { 2 } else { 1 }, 3);
	}
	ps.put(usize::from(wide), 1);
	if let Some(end) = border {
		ps.put(4, 3); // variable borders, one envelope
		ps.put(end - 1, 5);
	} else {
		ps.put(1, 3); // one fixed envelope
	}
	ps.put(0, 1); // IID frequency differential
	ps.put(0b1100, 4); // +2
	for _ in 1..bands {
		ps.put(0, 1);
	}
	ps.put(0, 1); // ICC frequency differential
	ps.put(0b1110, 4); // +2
	for _ in 1..bands {
		ps.put(0, 1);
	}
	if wide {
		let mut phase = Bits::default();
		phase.put(0, 2);
		phase.put(1, 1);
		for code in [0, 1] {
			phase.put(0, 1);
			phase.put(code, 3); // +1 IPD, +1 OPD
			phase.put(0xffff, 16); // zero deltas
		}
		phase.put(0, 1);
		ps.counted(&phase.bytes, false);
	}
	ps.bytes
}

/// 0 is a channel pair, 20 and 34 are mono with PS.
pub fn access_unit(mode: usize) -> Vec<u8> {
	block(mode == 0, &payload(mode))
}

pub fn block(pair: bool, sbr: &[u8]) -> Vec<u8> {
	let mut block = Bits::default();
	block.put(usize::from(pair), 3);
	block.put(0, 4);
	if pair {
		block.put(0, 1); // no common window
	}
	block.channel(182);
	if pair {
		block.channel(177);
	}
	block.put(6, 3);
	block.counted(sbr, true);
	block.put(7, 3);
	block.bytes
}

pub fn payload(mode: usize) -> Vec<u8> {
	let ext = if mode == 0 {
		Vec::new()
	} else {
		stereo(mode == 34, None)
	};
	extension(mode == 0, false, 0x40, &ext)
}

pub fn extension(pair: bool, trailing_attack: bool, harmonic: usize, ext: &[u8]) -> Vec<u8> {
	let mut sbr = Bits::default();
	sbr.put(13, 4);
	sbr.put(1, 1);
	sbr.put(0, 1); // 1.5 dB
	sbr.put(4, 4); // k0 = 12
	sbr.put(14, 4); // k2 = 24
	sbr.put(0, 5); // no crossover, reserved
	sbr.put(2, 2); // extra 1 only
	sbr.put(0, 5); // linear, 12 high bands, one noise band
	sbr.put(0, 1); // no extra data
	if pair {
		sbr.put(1, 1); // coupled
	}
	if trailing_attack {
		sbr.put(0b01000011, 8); // FIXVAR, one envelope, pointer 1
	} else {
		sbr.put(1, 5); // FIXFIX, one high-resolution envelope
	}
	sbr.put(0, if pair { 4 } else { 2 }); // frequency deltas
	sbr.put(2, 2); // inverse filtering
	sbr.put(36, 7);
	sbr.put(0, 22); // eleven zero deltas
	sbr.put(9, 5);
	if pair {
		sbr.put(12, 6); // balance
		sbr.put(0, 11);
		sbr.put(6, 5);
	}
	sbr.put(1, 1);
	sbr.put(harmonic, 12);
	if pair {
		sbr.put(0, 1);
	}
	sbr.put(usize::from(!ext.is_empty()), 1);
	if !ext.is_empty() {
		sbr.counted(ext, false);
	}
	sbr.bytes
}
