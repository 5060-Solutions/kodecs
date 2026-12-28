#![forbid(unsafe_code)]
use kodecs_aac_harness::he::{Stream, check};
use std::{fs, path::PathBuf};

#[test]
#[ignore = "requires ISO/IEC 14496-26 and FFmpeg 9.0, run he.sh"]
fn conformance() {
	let dir = PathBuf::from(std::env::var_os("AAC_VECTORS").expect("run he.sh"));
	for (name, oracle, kind) in [
		("al_sbr_cm_48_2", "al_sbr_hq_cm_48_2", Stream::Stereo),
		("al_sbr_cm_48_5.1", "al_sbr_hq_cm_48_5.1", Stream::Surround),
		(
			"al_sbr_sr_48_2_fsaac48",
			"al_sbr_hq_sr_48_2_fsaac48",
			Stream::SingleRate,
		),
		("al_sbr_ps_04_new", "al_sbr_ps_04_ur", Stream::Ps),
		("al_sbr_ps_06_new", "al_sbr_ps_06_ur", Stream::Ps),
	] {
		let result = check(
			&fs::read(dir.join(format!("{name}.aac"))).unwrap(),
			&fs::read(dir.join(format!("{name}.f32"))).unwrap(),
			&fs::read(dir.join(format!("{oracle}.s16"))).unwrap(),
			kind,
		);
		println!(
			"{name}, {} blocks, FFmpeg RMS {:.3e}, peak {:.3e}, ISO peak {:.3e}",
			result.frames, result.rms, result.peak, result.rounded
		);
	}
}

#[path = "../../kodecs-aac/tests/data/he.rs"]
mod he;

use kodecs_aac::Decoder;
use kodecs_aac::internals::{High, Matrix, QmfScratch, SbrFrame, reconstruct, side_info};

#[test]
fn unknown_extension_owns_the_rest_of_its_container() {
	for (pair, ext) in [
		// An unknown SBR extension containing a byte that looks like PS.
		(true, &[0xc0, 0x80][..]),
		// PS without IID or ICC. The unknown inner extension contains
		// bits that would signal a phase extension without IID.
		(false, &[0xa4, 0x92, 0x47, 0xf8]),
	] {
		let asc = if pair { [0x13, 0x10] } else { [0x13, 0x08] };
		let mut decoder = Decoder::new(&asc).unwrap();
		let block = he::block(pair, &he::extension(pair, false, 0, ext));
		assert_eq!(decoder.decode_interleaved(&block, &mut [0.0; 4096]), Ok(2048));
	}
}

#[test]
fn a_trailing_attack_does_not_start_a_tone_in_the_next_frame() {
	let render = |trailing, harmonic| {
		let payload = he::extension(false, trailing, harmonic, &[]);
		let span = (payload.len() as u32) << 16;
		let config = kodecs_aac::internals::parse_config(&[0x13, 0x08]).unwrap();
		let mut frame = SbrFrame::new();
		let mut state = High::new();
		let mut bands = Matrix::new();
		let mut scratch = QmfScratch::new();
		for _ in 0..2 {
			side_info(&payload, span, config, &mut frame).unwrap();
			reconstruct(&frame, false, &[0.0; 1024], &mut state, &mut bands, &mut scratch).unwrap();
		}
		bands
	};
	assert_eq!(render(true, 0x40), render(true, 0));
	// The last two subbands have no patch source, but receive noise
	// and an explicitly requested sinusoid even with a silent core.
	let noise = render(false, 0);
	let tone = render(false, 1);
	assert!(noise.x[0][23].re != 0.0 || noise.x[0][23].im != 0.0);
	assert_ne!(tone.x[0][23], noise.x[0][23]);
}

#[test]
fn ps_holds_phase_after_the_last_border() {
	let held = |first: &[u8], ext: &[u8]| {
		let mut decoder = Decoder::new(&[0x13, 0x08]).unwrap();
		let mut pcm = [0.0; 4096];
		decoder.decode_interleaved(first, &mut pcm).unwrap();
		let next = he::block(false, &he::extension(false, false, 0x40, ext));
		decoder.decode_interleaved(&next, &mut pcm).unwrap();
		pcm
	};
	let full = he::access_unit(34);
	let expected = held(&full, &[]);
	// PS without a header, zero envelopes and zero extension bytes.
	assert_eq!(held(&full, &[0x80, 0]), expected);
	let short = he::block(false, &he::extension(false, false, 0x40, &he::stereo(true, Some(16))));
	// Once the synthesis delay drains, the held coefficients must
	// agree regardless of the preceding envelope's interpolation time.
	assert_eq!(held(&short, &[])[2048..], expected[2048..]);
}
