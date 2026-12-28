//! Give each fuzzer valid framing, including raw access units without ADTS.
#![forbid(unsafe_code)]

fn main() -> std::io::Result<()> {
	let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect("usage: fuzz-seeds <dir>"));
	for (i, (target, data)) in kodecs_aac::fuzz::seeds().into_iter().enumerate() {
		let dir = root.join(target);
		std::fs::create_dir_all(&dir)?;
		std::fs::write(dir.join(format!("{i}.bin")), data)?;
	}
	Ok(())
}
