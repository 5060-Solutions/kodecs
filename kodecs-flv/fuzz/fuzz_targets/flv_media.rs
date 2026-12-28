#![no_main]

use kodecs_flv::Tracks;
use libfuzzer_sys::fuzz_target;

fn round_trip(video: bool, data: &[u8]) {
	if let Ok(tracks) = Tracks::parse(video, data) {
		let header = tracks.header();
		let encoded = header.encode(tracks).expect("a parsed body must encode");
		assert_eq!(encoded, data, "media parser/writer changed the wire bytes");
	}
}

fuzz_target!(|data: &[u8]| {
	round_trip(true, data);
	round_trip(false, data);
});
