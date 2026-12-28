//! Shared by the nightly libFuzzer shims and stable corpus replay.
#![forbid(unsafe_code)]
#![cfg_attr(
	not(test),
	deny(
		clippy::unwrap_used,
		clippy::expect_used,
		clippy::panic,
		clippy::indexing_slicing,
		clippy::arithmetic_side_effects
	)
)]
use crate::{Fragment, Init, Result, api, boxes::id, inspect::entries, tables::*, writer};
use std::num::NonZeroU32;

/// Exercise typed traversal and raw framing separately, including truncated input.
pub fn metadata(data: &[u8]) {
	if let Ok(init) = Init::parse(data) {
		for track in init.tracks().flatten() {
			for _ in track.entries() {}
		}
		for _ in init.defaults() {}
	}
	if let Ok(fragment) = Fragment::parse(data) {
		for _ in fragment.tracks() {}
	}
	let _ = api::esds(data);
	let _ = api::audio_esds(data);
	if let Ok(raw) = api::descriptions(data) {
		let mut encoded = Vec::new();
		for entry in entries(raw).flatten() {
			let _ = writer::entry(&mut encoded, entry);
		}
	}
	if let Ok(header) = api::header(data) {
		let _ = api::describe(
			header.kind,
			data.get(usize::from(header.header_len)..).unwrap_or_default(),
		);
		if let Some(n) = header.size {
			let _ = writer::write_header(&mut Vec::new(), header.kind, n);
		}
	}
	if let Ok(text) = core::str::from_utf8(data) {
		let _ = writer::nul_terminated(&mut Vec::new(), text);
		let _ = writer::timing(&mut Vec::new(), id(b"mdhd"), NonZeroU32::MIN, None, Some(text));
	}
}

/// Never exhaust a count-only table. A single row suffices to exercise
/// the field layout and leaves work proportional to input bytes.
pub fn tables(data: &[u8]) {
	let _ = probe(data);
	if let Ok(t) = TrunView::new(data) {
		let _ = t.data_offset();
		let _ = t.iter().next();
	}
	if let Ok(t) = StszView::new(data) {
		if let Some(size) = t.constant() {
			let _ = writer::constant_sizes(&mut Vec::new(), size, 1);
		}
		let _ = t.iter().next();
	}
}

fn probe(data: &[u8]) -> Result<()> {
	macro_rules! check {
        ($($view:ident),*) => {
            $(if let Ok(t) = $view::new(data) { t.iter().next().transpose()?; })*
        }
    }
	check!(CttsView, SttsView, StscView, StcoView, Co64View, StssView, ElstView);
	Ok(())
}
