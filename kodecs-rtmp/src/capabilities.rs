use crate::amf0::{Properties, Value};
use crate::api;

pub(crate) const FOURCC_CAN_DECODE: u32 = 0x01;
pub(crate) const FOURCC_CAN_FORWARD: u32 = 0x04;

/// The most entries one FourCC advertisement may carry. Enhanced RTMP defines about a dozen
/// codecs, so a longer one is malformed and is ignored like any other malformed value, which
/// keeps a single connect message from retaining a list as long as the message.
#[cfg(test)]
const MAX_FOURCC_ENTRIES: usize = 64;

/// The Enhanced RTMP FourCCs a peer advertised for one media kind.
#[derive(Debug, PartialEq, Clone, Default)]
pub struct FourCcSupport {
	/// Whether the peer advertised the `*` wildcard.
	pub any: bool,
	/// The explicit FourCC allow-list.
	pub fourccs: Vec<[u8; 4]>,
}

#[cfg(test)]
fn exact_u32(number: f64) -> Option<u32> {
	api::exact_u32(number.to_bits())
}

pub(crate) fn parse_caps_ex(properties: Properties<'_>) -> u32 {
	api::mask(properties.get("capsEx").map(Value::wire))
}

pub(crate) fn parse_fourcc_list(value: Value<'_>) -> FourCcSupport {
	support(value, None)
}

pub(crate) fn parse_fourcc_info_map(value: Value<'_>, accepted: u32) -> FourCcSupport {
	support(value, Some(accepted))
}

fn support(value: Value<'_>, accepted: Option<u32>) -> FourCcSupport {
	let mut bytes = Vec::new();
	let any = api::fourcc(value.wire(), accepted, &mut bytes).expect("validated AMF0 value");
	let (codes, tail) = bytes.as_chunks::<4>();
	assert!(tail.is_empty(), "native FourCC width");
	let mut fourccs = codes.to_vec();
	fourccs.sort_unstable();
	fourccs.dedup();
	FourCcSupport { any, fourccs }
}

pub(crate) fn merge_fourcc_support(target: &mut FourCcSupport, source: FourCcSupport) {
	target.any |= source.any;
	target.fourccs.extend(source.fourccs);
	target.fourccs.sort_unstable();
	target.fourccs.dedup();
}

#[cfg(test)]
mod test;
