//! Timed by the native swole runner. Keep a whole batch in the module.
#![forbid(unsafe_code)]
mod work;

fn main() {
	let stage = env!("AAC_STAGE");
	let mut work = work::Work::new(if stage == "v1" { 0 } else { 34 });
	for _ in 0..1024 {
		match stage {
			"sbr" => work.sbr(),
			"ps" => work.ps(),
			"v1" | "v2" => assert!(work.decode().is_finite()),
			_ => unreachable!(),
		}
	}
}
