#![no_main]

libfuzzer_sys::fuzz_target!(|data: &[u8]| kodecs_aac::fuzz::aac_encode(data));
