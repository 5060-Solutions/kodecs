//! Compile only from he.sh so neither the workspace nor its packages
//! depend on the presence of the conformance data.
#![forbid(unsafe_code)]
#[path = "../src/he.rs"]
mod he;

macro_rules! vector {
	($name:literal, $oracle:literal, $kind:ident) => {
		he::check(
			include_bytes!(concat!(env!("AAC_VECTORS"), "/", $name, ".aac")),
			include_bytes!(concat!(env!("AAC_VECTORS"), "/", $name, ".f32")),
			include_bytes!(concat!(env!("AAC_VECTORS"), "/", $oracle, ".s16")),
			he::Stream::$kind,
		)
	};
}

fn main() {
	vector!("al_sbr_cm_48_2", "al_sbr_hq_cm_48_2", Stereo);
	vector!("al_sbr_cm_48_5.1", "al_sbr_hq_cm_48_5.1", Surround);
	vector!("al_sbr_sr_48_2_fsaac48", "al_sbr_hq_sr_48_2_fsaac48", SingleRate);
	vector!("al_sbr_ps_04_new", "al_sbr_ps_04_ur", Ps);
	vector!("al_sbr_ps_06_new", "al_sbr_ps_06_ur", Ps);
}
