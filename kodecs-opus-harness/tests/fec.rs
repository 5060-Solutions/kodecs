//! RFC 6716 LBRR against scalar libopus 1.6.1, including the carrier after each loss.
#![forbid(unsafe_code)]

use kodecs_opus::packet;
use kodecs_opus_harness::stream::{Mode, Source, Spec, self_delimited};
use kodecs_opus_harness::{
	Application, Decode, DecoderConfig, Diff, Encode, EncoderConfig, Error, Implementation, InbandFec, Mapping, Signal,
	Version,
};

const C: Implementation = Implementation::Libopus(Version::V1_6_1);
const RUST: Implementation = Implementation::KodecsOpus;
const POLICIES: [InbandFec; 3] = [InbandFec::Off, InbandFec::On, InbandFec::ExceptMusic];

fn spec(mode: Mode, channels: u8, ms: usize) -> Spec {
	let (sample_rate, bitrate, source, signal) = match mode {
		Mode::Silk => (
			16_000,
			if channels == 1 { 24_000 } else { 36_000 },
			Source::Speech,
			Signal::Voice,
		),
		Mode::Hybrid => (
			48_000,
			if channels == 1 { 40_000 } else { 56_000 },
			Source::Speech,
			Signal::Voice,
		),
		Mode::Celt => (48_000, 96_000, Source::Music, Signal::Music),
	};
	Spec {
		name: "fec",
		encoder: EncoderConfig {
			sample_rate,
			channels,
			application: Application::Voip,
			signal,
			dtx: false,
			bitrate,
		},
		frame: ms * sample_rate as usize / 1000,
		source,
		seconds: 1,
		mode,
	}
}

fn protect(encoder: &mut dyn Encode, policy: InbandFec, loss: u8) {
	encoder.set_inband_fec(policy).unwrap();
	encoder.set_packet_loss_perc(loss).unwrap();
}

fn encode(encoder: &mut dyn Encode, frame: &[f32]) -> Vec<u8> {
	let mut packet = vec![0; 1276 * 6];
	let size = encoder.encode(frame, &mut packet).unwrap();
	packet.truncate(size);
	packet
}

/// Compare every sample and the range, even on a concealment path. libopus can
/// report a nonzero range after reading the flags of a carrier without LBRR.
struct Pair {
	ours: Box<dyn Decode>,
	reference: Box<dyn Decode>,
	channels: usize,
}

impl Pair {
	fn new(mapping: Mapping, sample_rate: u32, gain: i16) -> Self {
		let config = DecoderConfig {
			sample_rate,
			mapping,
			gain,
		};
		Self {
			ours: RUST.decoder(&config).unwrap(),
			reference: C.decoder(&config).unwrap(),
			channels: config.mapping.table.len(),
		}
	}

	#[track_caller]
	fn decode(&mut self, packet: &[u8], samples: usize, fec: bool, integer: bool) -> u32 {
		let len = self.channels * samples;
		if integer {
			let mut actual = vec![0; len];
			let mut expected = vec![0; len];
			let call = |decoder: &mut dyn Decode, pcm: &mut [i16]| {
				if fec {
					decoder.decode_fec_i16(packet, pcm)
				} else {
					decoder.decode_i16(packet, pcm)
				}
			};
			assert_eq!(call(self.reference.as_mut(), &mut expected), Ok(samples));
			assert_eq!(call(self.ours.as_mut(), &mut actual), Ok(samples));
			let mismatch = actual.iter().zip(expected).position(|(&a, b)| a != b);
			assert_eq!(mismatch, None, "signed PCM, fec={fec}");
		} else {
			let mut actual = vec![0.; len];
			let mut expected = vec![0.; len];
			let call = |decoder: &mut dyn Decode, pcm: &mut [f32]| {
				if fec {
					decoder.decode_fec(packet, pcm)
				} else {
					decoder.decode(packet, pcm)
				}
			};
			assert_eq!(call(self.reference.as_mut(), &mut expected), Ok(samples));
			assert_eq!(call(self.ours.as_mut(), &mut actual), Ok(samples));
			let diff = Diff::new(&expected, &actual);
			assert!(diff.exact(), "float PCM, fec={fec}: {diff}");
		}
		let range = self.reference.final_range().unwrap();
		assert_eq!(self.ours.final_range(), Ok(range), "fec={fec}");
		range
	}
}

#[test]
fn policies_match_packets_ranges_and_pcm() {
	for channels in [1, 2] {
		for (mode, ms) in [
			(Mode::Silk, 10),
			(Mode::Silk, 20),
			(Mode::Silk, 40),
			(Mode::Silk, 60),
			(Mode::Hybrid, 10),
			(Mode::Hybrid, 20),
			(Mode::Hybrid, 60),
			(Mode::Celt, 5),
			(Mode::Celt, 20),
		] {
			let spec = spec(mode, channels, ms);
			let pcm = spec.pcm();
			for policy in POLICIES {
				let mut ours = RUST.encoder(&spec.encoder).unwrap();
				let mut reference = C.encoder(&spec.encoder).unwrap();
				for encoder in [ours.as_mut(), reference.as_mut()] {
					protect(encoder, policy, 15);
				}
				let mut decoder = Pair::new(Mapping::family0(channels).unwrap(), spec.encoder.sample_rate, 0);
				let mut lbrr = false;
				let expected_mode = if mode == Mode::Celt && ms >= 10 && policy == InbandFec::On {
					Mode::Hybrid
				} else {
					mode
				};
				for (i, input) in pcm.chunks_exact(spec.frame * channels as usize).take(12).enumerate() {
					let packet = encode(reference.as_mut(), input);
					let actual = encode(ours.as_mut(), input);
					assert_eq!(Mode::of(&packet), Some(expected_mode), "{spec:?} {policy:?} packet {i}");
					assert_eq!(
						ours.final_range(),
						reference.final_range(),
						"{spec:?} {policy:?} packet {i}"
					);
					assert_eq!(actual, packet, "{spec:?} {policy:?} packet {i}");
					assert_eq!(
						decoder.decode(&actual, spec.frame, false, false),
						reference.final_range().unwrap()
					);
					lbrr |= packet::has_lbrr(&packet).unwrap();
				}
				assert_eq!(
					lbrr,
					policy != InbandFec::Off && expected_mode != Mode::Celt,
					"{spec:?} {policy:?}"
				);
			}
		}
	}
}

#[test]
fn loss_thresholds_and_reset_match_libopus() {
	let spec = spec(Mode::Silk, 1, 20);
	let mut ours = RUST.encoder(&spec.encoder).unwrap();
	let mut reference = C.encoder(&spec.encoder).unwrap();
	let pcm = spec.pcm();
	for (rate, loss) in [
		(24_000, 10),
		(21_000, 10),
		(19_000, 5),
		(19_000, 6),
		(16_000, 25),
		(12_000, 100),
		(24_000, 1),
		(24_000, 0),
	] {
		for encoder in [ours.as_mut(), reference.as_mut()] {
			encoder.set_bitrate(rate).unwrap();
			protect(encoder, InbandFec::On, loss);
			assert_eq!(encoder.set_packet_loss_perc(101), Err(Error::BadArg));
			encoder.reset().unwrap();
		}
		for frame in pcm.chunks_exact(spec.frame).take(5) {
			assert_eq!(
				encode(ours.as_mut(), frame),
				encode(reference.as_mut(), frame),
				"{rate} {loss}"
			);
			assert_eq!(ours.final_range(), reference.final_range());
		}
	}
}

fn carriers(mode: Mode, channels: u8, ms: usize) -> Vec<Vec<u8>> {
	let spec = spec(mode, channels, ms);
	let mut enc = C.encoder(&spec.encoder).unwrap();
	protect(enc.as_mut(), InbandFec::ExceptMusic, 15);
	let packets: Vec<_> = spec
		.pcm()
		.chunks_exact(spec.frame * channels as usize)
		.take(13)
		.map(|frame| encode(enc.as_mut(), frame))
		.collect();
	for packet in &packets {
		assert_eq!(Mode::of(packet), Some(mode), "{spec:?}");
		assert_eq!(packet[0] & 4 != 0, channels == 2, "{spec:?}");
	}
	for gap in [1, 2] {
		let has_lbrr = packets
			.iter()
			.skip(gap)
			.step_by(gap + 1)
			.any(|p| packet::has_lbrr(p).unwrap());
		assert_eq!(has_lbrr, mode != Mode::Celt, "{spec:?} gap {gap}");
	}
	packets
}

fn losses(mapping: Mapping, ms: usize, packets: &[Vec<u8>]) {
	for integer in [false, true] {
		// Alternate losses, then lose two consecutive packets at a time.
		// Decode each carrier too, checking state after every recovery.
		for gap in [1, 2] {
			let mut pair = Pair::new(mapping.clone(), 48_000, 18 * 256);
			for packet in packets.iter().skip(gap).step_by(gap + 1) {
				pair.decode(packet, gap * ms * 48, true, integer);
				pair.decode(packet, ms * 48, false, integer);
			}
		}
	}
}

#[test]
fn alternating_and_burst_losses_match_libopus() {
	for ms in [10, 20, 40, 60] {
		// libopus's surround encoder forces coupled streams to CELT. Frame
		// the streams ourselves to cover coupled SILK + independent fallback.
		let coupled = carriers(Mode::Silk, 2, ms);
		let mapping = Mapping {
			streams: 2,
			coupled: 1,
			table: vec![0, 2, 1, 255],
		};
		for mode in [Mode::Silk, Mode::Hybrid, Mode::Celt] {
			let mono = carriers(mode, 1, ms);
			losses(Mapping::family0(1).unwrap(), ms, &mono);
			losses(Mapping::family0(2).unwrap(), ms, &carriers(mode, 2, ms));
			let multi: Vec<_> = coupled
				.iter()
				.zip(&mono)
				.map(|(first, last)| {
					let mut packet = self_delimited(first);
					packet.extend_from_slice(last);
					packet
				})
				.collect();
			losses(mapping.clone(), ms, &multi);
			let mut pair = Pair::new(mapping.clone(), 48_000, 0);
			let mut short = vec![0.; ms * 24 * pair.channels];
			for decoder in [&mut pair.ours, &mut pair.reference] {
				assert_eq!(decoder.decode_fec(&multi[0], &mut short), Err(Error::BufferTooSmall));
			}
		}
	}
}

#[test]
fn no_lbrr_still_reads_the_silk_flags() {
	for mode in [Mode::Silk, Mode::Hybrid] {
		let spec = spec(mode, 1, 20);
		let mut enc = C.encoder(&spec.encoder).unwrap();
		let mut pair = Pair::new(Mapping::family0(1).unwrap(), 48_000, 24 * 256);
		for (i, input) in spec.pcm().chunks_exact(spec.frame).take(8).enumerate() {
			let packet = encode(enc.as_mut(), input);
			assert_eq!(Mode::of(&packet), Some(mode));
			assert!(!packet::has_lbrr(&packet).unwrap());
			let range = pair.decode(&packet, 960, true, i % 2 == 0);
			assert_ne!(range, 0);
			pair.decode(&packet, 960, false, true);
		}
	}
}

#[test]
fn plc_after_transition_does_not_discard_the_next_lbrr() {
	// Request CELT after SILK. The transition packet is still SILK but
	// carries a CELT tail, so a separate PLC call conceals using CELT.
	let spec = spec(Mode::Silk, 1, 20);
	let mut enc = C.encoder(&spec.encoder).unwrap();
	let pcm = spec.pcm();
	let mut packets = pcm.chunks_exact(spec.frame);
	let mut pair = Pair::new(Mapping::family0(1).unwrap(), 48_000, 0);
	for input in packets.by_ref().take(5) {
		pair.decode(&encode(enc.as_mut(), input), 960, false, false);
	}
	enc.set_signal(Signal::Music).unwrap();
	enc.set_bitrate(64_000).unwrap();
	let transition = encode(enc.as_mut(), packets.next().unwrap());
	assert_eq!(Mode::of(&transition), Some(Mode::Silk));
	pair.decode(&transition, 960, false, false);
	pair.decode(&[], 960, false, false);
	enc.set_signal(Signal::Voice).unwrap();
	enc.set_bitrate(24_000).unwrap();
	protect(enc.as_mut(), InbandFec::On, 10);
	let carrier = packets.take(3).map(|input| encode(enc.as_mut(), input)).last().unwrap();
	assert!(packet::has_lbrr(&carrier).unwrap());
	assert_ne!(pair.decode(&carrier, 960, true, false), 0);
	pair.decode(&carrier, 960, false, false);
}
