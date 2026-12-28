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
use crate::{Fragment, Init, Result, api, boxes::id, inspect::entries, mp4::Index, tables::*, writer};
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
	if let Ok((version, raw)) = api::descriptions(data) {
		let mut encoded = Vec::new();
		for entry in entries(raw, version).flatten() {
			let _ = writer::entry(&mut encoded, entry);
		}
	}
	if let Ok(header) = api::header(data) {
		for version in 0..2 {
			let _ = api::describe(
				header.kind,
				data.get(usize::from(header.header_len)..).unwrap_or_default(),
				version,
			);
		}
		if let Some(n) = header.size {
			let _ = writer::write_header(&mut Vec::new(), header.kind, n);
		}
	}
	if let Ok(text) = core::str::from_utf8(data) {
		let _ = writer::nul_terminated(&mut Vec::new(), text);
		let _ = writer::timing(&mut Vec::new(), id(b"mdhd"), NonZeroU32::MIN, None, Some(text));
	}
}

/// Index a file, and check what the index promises of any input.
pub fn index(data: &[u8]) {
	let Ok(index) = Index::parse(data) else { return };
	let mut count = 0usize;
	for track in &index.tracks {
		let _ = track.entry();
		assert_ne!(track.timescale, 0);
		assert!(track.samples.first().is_none_or(|sample| sample.keyframe));
		for sample in &track.samples {
			let range = usize::try_from(sample.offset).ok().and_then(|start| {
				let end = start.checked_add(usize::try_from(sample.size).ok()?)?;
				data.get(start..end)
			});
			assert!(range.is_some_and(|bytes| !bytes.is_empty()));
		}
		count = count.saturating_add(track.samples.len());
	}
	assert!(count <= data.len());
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
