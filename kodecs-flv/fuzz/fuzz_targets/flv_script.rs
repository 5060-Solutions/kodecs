#![no_main]

use kodecs_flv::Script;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
	if let Ok(script) = Script::parse(data) {
		assert_eq!(script.encode().expect("a parsed script must encode"), data);
	}
});
