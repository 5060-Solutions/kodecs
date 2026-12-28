//! RFC 6716 §4.1 range coder, ported from libopus's celt/ent{code,dec,enc}.c.
//! Copyright (c) 2001-2011 Timothy B. Terriberry and 2008-2009 Xiph.Org Foundation.

mod decoder;
mod encoder;

pub(crate) use decoder::Decoder;
pub(crate) use encoder::{Checkpoint, Encoder};

/// Fractional bit counts are measured in units of one eighth of a bit.
pub(crate) const BIT_RESOLUTION: u32 = 3;

#[cfg(test)]
mod test;
