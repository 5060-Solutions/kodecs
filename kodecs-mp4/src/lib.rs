//! Borrowed, sans-I/O ISO base media file format inspection.
//! See [`Init`] and [`Fragment`] for metadata, and [`mp4::Index`] for a file's samples. Only the private generated runtime uses unsafe code.
#![expect(
	clippy::allow_attributes,
	clippy::allow_attributes_without_reason,
	reason = "mir2rs emits its own lint attributes"
)]
#![allow(
	unnameable_types,
	reason = "mir2rs keeps internal signal payloads public inside its generated module"
)]
include!(concat!(env!("OUT_DIR"), "/private.rs"));

mod boxes;
mod error;
pub mod fmp4;
#[doc(hidden)]
pub mod fuzz;
mod inspect;
pub mod mp4;
mod tables;
#[cfg(test)]
mod test;
mod writer;

pub use error::{Error, FourCC, Result};
pub use inspect::{Audio, Defaults, Esds, Fragment, FragmentTrack, Init, SampleEntry, Track, Visual};
