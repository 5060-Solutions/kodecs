//! SILK, whose codec is in Rattle, behind an allocation and a range coder's buffer.

mod decoder;
mod encoder;
#[cfg(feature = "internals")]
pub(crate) mod internals;
#[cfg(test)]
mod test;

pub(crate) use crate::api::{SignalType, SilkControl as Control, SilkEncoderControl, SilkPrefill as Prefill};
pub(crate) use decoder::Decoder;
pub(crate) use encoder::Encoder;
