//! The public API over the codec in Rattle, which leaves allocation to it.

mod decoder;
mod encoder;
mod error;
pub mod packet;
#[cfg(test)]
mod test;
#[cfg(feature = "internals")]
pub(crate) mod workloads;

pub use decoder::{Decoder, Mapping};
pub use encoder::{Application, Encoder, InbandFec, Signal};
pub use error::Error;

/// Build a fixed buffer one element at a time, without a full-size stack temporary.
fn heap_array<T, const N: usize>(init: impl FnMut() -> T) -> Result<Box<[T; N]>, Error> {
	let mut values = Vec::new();
	values.try_reserve_exact(N).map_err(|_| Error::AllocFail)?;
	values.resize_with(N, init);
	values.into_boxed_slice().try_into().map_err(|_| Error::Internal)
}

/// A deterministic pseudo-random sequence in [-1, 1), for kernels' tests and benchmarks.
#[cfg(any(test, feature = "internals"))]
fn noise(len: usize, seed: u32) -> Vec<f32> {
	let mut state = seed;
	(0..len)
		.map(|_| {
			state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
			(state >> 8) as f32 / (1u32 << 23) as f32 - 1.0
		})
		.collect()
}
