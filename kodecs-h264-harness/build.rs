//! Let the test runner schedule and bound each conformance stream independently.

use std::env;
use std::fmt::Write;
use std::fs;
use std::path::PathBuf;

fn main() {
	println!("cargo::rerun-if-changed=conformance.txt");
	let mut tests = String::new();
	for line in include_str!("conformance.txt").lines() {
		if line.is_empty() || line.starts_with('#') {
			continue;
		}
		let name = line.split_whitespace().next().expect("stream name");
		assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
		let test = name.to_ascii_lowercase();
		writeln!(tests, "#[test] fn {test}() {{ check({name:?}); }}").unwrap();
	}
	let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
	fs::write(out.join("streams.rs"), tests).unwrap();
}
