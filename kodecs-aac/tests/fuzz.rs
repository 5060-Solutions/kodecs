#![cfg(feature = "fuzz")]
#![forbid(unsafe_code)]
use kodecs_aac::fuzz::*;

#[test]
fn replay() {
	for (name, seed) in seeds() {
		match name {
			"aac_asc" => aac_asc(&seed),
			"aac_adts" => aac_adts(&seed),
			"aac_decode" => aac_decode(&seed),
			"aac_encode" => aac_encode(&seed),
			"aac_sbr" => aac_sbr(&seed),
			_ => panic!("unknown target {name}"),
		}
	}
}

/// Minimized failures under fuzz/regressions/<target> run on stable too.
#[test]
fn regressions() -> std::io::Result<()> {
	let root = std::path::PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("fuzz/regressions");
	for (name, target) in [
		("aac_asc", aac_asc as fn(&[u8])),
		("aac_adts", aac_adts),
		("aac_decode", aac_decode),
		("aac_encode", aac_encode),
		("aac_sbr", aac_sbr),
	] {
		let dir = root.join(name);
		if dir.try_exists()? {
			for file in std::fs::read_dir(dir)? {
				target(&std::fs::read(file?.path())?);
			}
		}
	}
	Ok(())
}
