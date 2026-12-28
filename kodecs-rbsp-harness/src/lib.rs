//! Test the standalone RBSP translation, including its run-time SIMD dispatch.
#![expect(
	clippy::allow_attributes,
	clippy::allow_attributes_without_reason,
	reason = "mir2rs emits its own lint attributes in the generated modules"
)]

include!(concat!(env!("OUT_DIR"), "/generated/lib.rs"));

// Compile the interpreter's wrapper against the translated search.
#[cfg(test)]
mod start_code {
	pub(super) use crate::find;
}

#[cfg(test)]
#[path = "../../rattle/rbsp/src/cases.rt"]
#[rustfmt::skip]
mod cases;

#[cfg(test)]
mod test;
