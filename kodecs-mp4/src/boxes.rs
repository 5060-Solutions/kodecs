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
use crate::{Error, FourCC, Result, api};

pub(crate) const fn id(kind: &[u8; 4]) -> u32 {
	u32::from_be_bytes(*kind)
}

pub(crate) fn required<'a>(data: &'a [u8], parent: Option<u32>, kind: &[u8; 4]) -> Result<&'a [u8]> {
	api::unique(data, parent, id(kind))
		.map_err(Error::fault)?
		.ok_or(Error::Missing(FourCC::new(*kind)))
}

// A flat sibling cursor. Descent is only through the fixed typed grammar in
// metadata.rt and entry.rt. The longest path is moov/trak/mdia/minf/stbl/
// stsd/mp4a/wave/esds. No back edge follows an ID or enters an opaque body.
pub(crate) fn siblings(
	mut data: &[u8],
	parent: u32,
	kind: Option<u32>,
) -> impl Iterator<Item = Result<api::BoxRef<'_>>> {
	core::iter::from_fn(move || {
		let rest = core::mem::take(&mut data);
		if rest.is_empty() {
			return None;
		}
		let value = match kind {
			Some(want) => api::find(rest, Some(parent), want),
			None => api::next_box(rest, Some(parent)),
		};
		match value {
			Ok(Some(child)) => {
				data = child.rest;
				Some(Ok(child))
			}
			Ok(None) => None,
			Err(e) => Some(Err(Error::fault(e))),
		}
	})
}
