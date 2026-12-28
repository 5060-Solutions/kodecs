//! Bounded timed-text sample framing for WebVTT and TTML.

use crate::{Error, FourCC, Result, api};

/// One WebVTT cue in an `wvtt` sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue<'a> {
	/// Optional cue identifier.
	pub id: Option<&'a str>,
	/// Cue settings, such as `line:90% align:center`.
	pub settings: Option<&'a str>,
	/// Optional inline timestamp origin for this cue.
	pub origin: Option<&'a str>,
	/// Cue payload without a trailing NUL.
	pub text: &'a str,
}

/// Append WebVTT cue boxes to one sample. Text is copied only into the output.
pub fn write_wvtt(cues: &[Cue<'_>], out: &mut Vec<u8>) -> Result<()> {
	let start = out.len();
	if cues.is_empty() {
		api::empty_wvtt(out).map_err(Error::fault)?;
		return Ok(());
	}
	for cue in cues {
		let result = api::wvtt(
			out,
			cue.id.unwrap_or("").as_bytes(),
			cue.settings.unwrap_or("").as_bytes(),
			cue.origin.unwrap_or("").as_bytes(),
			cue.text.as_bytes(),
		)
		.map_err(Error::fault);
		if let Err(error) = result {
			out.truncate(start);
			return Err(error);
		}
	}
	Ok(())
}

/// Validate a complete WebVTT sample made of `vttc` cue boxes or one empty `vtte` box.
pub fn validate_wvtt(data: &[u8]) -> Result<()> {
	api::check_wvtt(data).map_err(Error::fault)
}

/// Read the cues in a complete WebVTT sample without copying their text.
/// `vtte` and `vtta` comment samples produce no cues.
pub fn read_wvtt(data: &[u8]) -> Result<Vec<Cue<'_>>> {
	validate_wvtt(data)?;
	let mut rest = data;
	let mut cues = Vec::new();
	while !rest.is_empty() {
		let boxed = api::next_box(rest, None)
			.map_err(Error::fault)?
			.ok_or(Error::Invalid(FourCC::new(*b"wvtt")))?;
		rest = boxed.rest;
		if boxed.kind != u32::from_be_bytes(*b"vttc") {
			continue;
		}
		let mut body = boxed.body;
		let mut id = None;
		let mut settings = None;
		let mut origin = None;
		let mut text = None;
		while !body.is_empty() {
			let child = api::next_box(body, Some(u32::from_be_bytes(*b"vttc")))
				.map_err(Error::fault)?
				.ok_or(Error::Invalid(FourCC::new(*b"vttc")))?;
			body = child.rest;
			let value = core::str::from_utf8(child.body).map_err(|_| Error::Invalid(FourCC::new(*b"wvtt")))?;
			let slot = match child.kind {
				0x6964_656e => &mut id,
				0x7374_7467 => &mut settings,
				0x6374_696d => &mut origin,
				0x7061_796c => &mut text,
				_ => return Err(Error::Invalid(FourCC::new(*b"vttc"))),
			};
			if slot.is_some() {
				return Err(Error::Invalid(FourCC::new(*b"vttc")));
			}
			*slot = Some(value);
		}
		cues.push(Cue {
			id,
			settings,
			origin,
			text: text.ok_or(Error::Invalid(FourCC::new(*b"payl")))?,
		});
	}
	Ok(cues)
}

/// Validate a TTML sample before forwarding it as an `stpp` payload.
pub fn validate_stpp(data: &[u8]) -> Result<&str> {
	let text = core::str::from_utf8(data).map_err(|_| Error::Invalid(FourCC::new(*b"stpp")))?;
	api::stpp(data).map_err(Error::fault)?;
	Ok(text)
}
