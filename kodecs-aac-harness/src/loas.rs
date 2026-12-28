//! LOAS framing (ISO/IEC 14496-3, 1.7), which FFmpeg reads and which carries any `AudioSpecificConfig`. ADTS has no room for
//! `channelConfiguration` 12.

/// One `AudioSyncStream` with its own `StreamMuxConfig` for the unit.
pub fn frame(config: [u8; 2], unit: &[u8]) -> Vec<u8> {
	let mut bits: Vec<bool> = Vec::new();
	let mut put = |value: usize, width: u32| bits.extend((0..width).rev().map(|it| value >> it & 1 != 0));
	put(0, 1); // useSameStreamMux
	put(0, 1); // audioMuxVersion
	put(1, 1); // allStreamsSameTimeFraming
	put(0, 6); // numSubFrames
	put(0, 4); // numProgram
	put(0, 3); // numLayer
	put(usize::from(u16::from_be_bytes(config)), 16);
	put(0, 3); // frameLengthType
	put(0xff, 8); // latmBufferFullness
	put(0, 1); // otherDataPresent
	put(0, 1); // crcCheckPresent
	for _ in 0..unit.len() / 255 {
		put(255, 8);
	}
	put(unit.len() % 255, 8);
	for &it in unit {
		put(usize::from(it), 8);
	}
	let length = bits.len().div_ceil(8);
	assert!(length < 1 << 13);
	let mut out = vec![0x56, 0xe0 | (length >> 8) as u8, length as u8];
	for byte in bits.chunks(8) {
		out.push(byte.iter().enumerate().map(|(i, &it)| u8::from(it) << (7 - i)).sum());
	}
	out
}
