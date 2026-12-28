#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| kodecs_mp4::fuzz::fmp4_roundtrip(data));
