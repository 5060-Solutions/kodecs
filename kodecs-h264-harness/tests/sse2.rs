//! Check the SSE2 path even on AVX2 CPUs, isolated from the default vector tests.

#![cfg(target_arch = "x86_64")]

use kodecs_h264::internals::{self, Vectors};
use kodecs_h264_harness::conformance::{self, Archive};
use kodecs_h264_harness::kodecs::Kodecs;

include!(concat!(env!("OUT_DIR"), "/streams.rs"));

fn check(name: &str) {
	let forced = internals::with_vectors(Vectors::Sse2, || {
		let archive = Archive::open(conformance::stream(name).unwrap()).unwrap();
		archive.check(&mut Kodecs::new()).unwrap();
	});
	if !forced {
		println!("this CPU has no AVX2, so the default decoder already ran SSE2");
	}
}
