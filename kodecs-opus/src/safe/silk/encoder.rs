use super::{Prefill, SignalType, SilkEncoderControl};
use crate::api::{self, SilkError};
use crate::safe::{Error, heap_array, range};

/// A SILK encoder for up to two channels.
#[derive(Clone)]
pub(crate) struct Encoder {
	state: Box<[api::SilkEncoder; 1]>,
	/// Whether the next packet writes a symbol that no table holds.
	#[cfg(test)]
	corrupt: bool,
}

impl Encoder {
	/// An encoder that has encoded nothing yet.
	pub(crate) fn new() -> Result<Self, Error> {
		Ok(Self {
			state: heap_array(api::silk_encoder)?,
			#[cfg(test)]
			corrupt: false,
		})
	}

	pub(crate) fn reset(&mut self) {
		self.state[0].reset();
	}

	/// The first channel's `variable_HP_smth1_Q15`, which the Opus layer's high-pass filter follows.
	pub(crate) fn variable_hp_smth1_q15(&self) -> i32 {
		self.state[0].variable_hp_smth1_q15()
	}

	/// Whether SILK's DTX has stopped sending frames, as `OPUS_GET_IN_DTX` reads it.
	pub(crate) fn in_dtx(&self) -> bool {
		self.state[0].in_dtx()
	}

	/// Leave the range coder in an invalid state during the next packet.
	#[cfg(test)]
	pub(crate) fn corrupt_next_packet(&mut self) {
		self.corrupt = true;
	}

	/// Encode `input`, interleaved by `control.api_channels`, into `range`, returning the payload's size in bytes, or 0
	/// if there is nothing to send.
	///
	/// Prefilling takes 10 ms of input and no range coder, and only fills the buffers.
	/// `activity` is false when the Opus layer's voice activity detector found none.
	pub(crate) fn encode(
		&mut self,
		control: &mut SilkEncoderControl,
		input: &[f32],
		range: Option<&mut range::Encoder<'_>>,
		prefill: Prefill,
		activity: bool,
	) -> Result<usize, Error> {
		let state = &mut self.state[0];
		match range {
			Some(range) => {
				#[cfg(test)]
				if std::mem::take(&mut self.corrupt) {
					range.icdf(1, &[0], 8);
				}
				let (range, buf) = range.parts();
				state.encode(control, input, Some(range), buf, prefill, activity)
			}
			None => state.encode(control, input, None, &mut [], prefill, activity),
		}
		.map_err(|error| match error {
			SilkError::BadArg => Error::BadArg,
			SilkError::BufferTooSmall => Error::BufferTooSmall,
		})
	}
}

impl SilkEncoderControl {
	/// The control of an encoder at `api_sample_rate`, before its first packet.
	pub(crate) fn new(channels: usize, api_sample_rate: i32, complexity: i32) -> Self {
		Self {
			api_channels: channels,
			internal_channels: channels,
			api_sample_rate,
			max_internal_sample_rate: 16000,
			min_internal_sample_rate: 8000,
			desired_internal_sample_rate: 16000,
			payload_size_ms: 20,
			bit_rate: 25000,
			packet_loss_percentage: 0,
			complexity,
			lbrr_coded: false,
			use_dtx: false,
			use_cbr: false,
			max_bits: 0,
			to_mono: false,
			opus_can_switch: false,
			reduced_dependency: false,
			internal_sample_rate: 0,
			allow_bandwidth_switch: false,
			in_wb_mode_without_variable_lp: false,
			stereo_width_q14: 0,
			switch_ready: false,
			signal_type: SignalType::Inactive,
			offset: 0,
		}
	}
}
