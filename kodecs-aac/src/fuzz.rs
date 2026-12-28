//! Stable replay and libFuzzer use the same targets.
use crate::{Decoder, api, parse_adts, parse_config};

#[path = "../tests/data/he.rs"]
mod he;

/// Exercise arbitrary fill bytes without first passing the LC Huffman
/// decoder. Reuse the first header and time references on a second pass.
pub fn aac_sbr(bytes: &[u8]) {
	let Some((&kind, payload)) = bytes.split_first() else {
		return;
	};
	if payload.is_empty() || payload.len() > 269 {
		return;
	}
	let pair = u32::from(kind & 1);
	let config = parse_config(&[0x13, if pair == 1 { 0x10 } else { 0x08 }]).unwrap();
	let span = ((payload.len() as u32) << 16) | (pair << 25);
	let mut frame = api::SbrFrame::new();
	for _ in 0..2 {
		if api::side_info(payload, span, config, &mut frame).is_err() {
			break;
		}
	}
}

pub fn aac_asc(bytes: &[u8]) {
	if let Ok(cfg) = parse_config(bytes) {
		assert!((1..=8).contains(&cfg.channels));
		assert!(cfg.rate == cfg.core_rate || cfg.rate == 2 * cfg.core_rate);
		assert_eq!(Decoder::new(bytes).unwrap().config(), cfg);
	}
}

pub fn aac_adts(bytes: &[u8]) {
	if let Ok(header) = parse_adts(bytes) {
		assert!(usize::from(header.header_bytes) <= bytes.len());
		assert!(u16::from(header.header_bytes) <= header.frame_bytes);
		if let Ok(mut decoder) = Decoder::from_adts(bytes) {
			let mut pcm = vec![0.0; usize::from(header.blocks) * 8 * 2048];
			if let Some(frame) = bytes.get(..usize::from(header.frame_bytes))
				&& decoder.decode_interleaved(frame, &mut pcm).is_ok()
			{
				assert!(pcm.iter().all(|x| x.is_finite()));
			}
		}
	}
}

pub fn aac_decode(bytes: &[u8]) {
	// Also accept a bare AU, so reaching the decoder needs no valid container.
	let mut decoder = Decoder::new(&[0x12, 0x10]).unwrap();
	let mut pcm = [0.0; 2048];
	if decoder.decode_interleaved(bytes, &mut pcm).is_ok() {
		assert!(pcm.iter().all(|x| x.is_finite()));
	}
	if let Some((asc, raw)) = bytes.split_at_checked(2)
		&& let Ok(mut decoder) = Decoder::new(asc)
	{
		let mut pcm = [0.0; 8 * 2048];
		if decoder.decode_interleaved(raw, &mut pcm).is_ok() {
			assert!(pcm.iter().all(|x| x.is_finite()));
		}
	}
}

/// Both the nightly corpus and stable replay include the interpreter cases
/// and real audio with and without transport headers.
pub fn seeds() -> Vec<(&'static str, Vec<u8>)> {
	let mut seeds = vec![];
	for mode in [0, 20, 34] {
		let au = he::access_unit(mode);
		let mut raw = vec![0x13, if mode == 0 { 0x10 } else { 0x08 }];
		raw.extend_from_slice(&au);
		seeds.push(("aac_decode", raw));
		let mut fill = vec![u8::from(mode == 0)];
		fill.extend(he::payload(mode));
		seeds.push(("aac_sbr", fill));
	}
	for line in include_str!("../mir/cases.txt").lines() {
		let mut fields = line.split(' ');
		let name = fields.next().unwrap();
		let hex = fields.next().unwrap();
		let bytes: Vec<_> = (0..hex.len())
			.step_by(2)
			.map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
			.collect();
		match name {
			"config_cases" => seeds.push(("aac_asc", bytes)),
			"adts_cases" => seeds.push(("aac_adts", bytes)),
			"block_cases" => seeds.push(("aac_decode", bytes)),
			_ => {}
		}
	}
	let mut bytes = &include_bytes!("../tests/data/tones.aac")[..];
	while !bytes.is_empty() {
		let h = parse_adts(bytes).unwrap();
		let (frame, rest) = bytes.split_at(usize::from(h.frame_bytes));
		seeds.push(("aac_adts", frame.to_vec()));
		let raw = &frame[usize::from(h.header_bytes)..];
		seeds.push(("aac_decode", raw.to_vec()));
		for n in 0..raw.len().min(8) {
			seeds.push(("aac_decode", raw[..n].to_vec()));
		}
		bytes = rest;
	}
	seeds
}
