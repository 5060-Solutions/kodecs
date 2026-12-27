// Copyright 2022, 2024 The ChromiumOS Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.

//! Helpers around `VABuffer`s.

use std::rc::Rc;
use tracing::error;

use crate::bindings;
use crate::ffi_int;
use crate::va_check;
use crate::Context;
use crate::VaError;

/// A driver buffer owned by its context and allocated with `vaCreateBuffer`.
pub(crate) struct Buffer {
	context: Rc<Context>,
	id: bindings::VABufferID,
}

impl Buffer {
	fn create(
		context: Rc<Context>,
		kind: bindings::VABufferType::Type,
		ptr: *mut std::ffi::c_void,
		size: usize,
	) -> Result<Self, VaError> {
		let mut buffer_id = 0;
		let display = context.display();
		// The context belongs to this display. For input, libva copies one element
		// synchronously without writing through its non-const pointer. For coded
		// output a null pointer requests driver-allocated storage.
		va_check(unsafe {
			display.api().vaCreateBuffer(
				display.handle(),
				context.id(),
				kind,
				ffi_int(size)?,
				1,
				ptr,
				&mut buffer_id,
			)
		})?;
		Ok(Self { context, id: buffer_id })
	}

	pub(crate) fn from_param<T>(
		context: Rc<Context>,
		kind: bindings::VABufferType::Type,
		data: &T,
	) -> Result<Self, VaError> {
		Self::create(
			context,
			kind,
			std::ptr::from_ref(data).cast_mut().cast(),
			std::mem::size_of::<T>(),
		)
	}

	pub(crate) fn from_bytes(
		context: Rc<Context>,
		kind: bindings::VABufferType::Type,
		data: &[u8],
	) -> Result<Self, VaError> {
		let ptr = if data.is_empty() {
			std::ptr::null_mut()
		} else {
			data.as_ptr().cast_mut().cast()
		};
		Self::create(context, kind, ptr, data.len())
	}

	pub fn as_id_vec(buffers: &[Self]) -> Vec<bindings::VABufferID> {
		buffers.iter().map(|buffer| buffer.id).collect()
	}
}

impl Drop for Buffer {
	fn drop(&mut self) {
		// Safe because this buffer was created by `vaCreateBuffer` on this context.
		let status = va_check(unsafe {
			self.context
				.display()
				.api()
				.vaDestroyBuffer(self.context.display().handle(), self.id)
		});
		if let Err(e) = status {
			error!("vaDestroyBuffer failed: {e}");
		}
	}
}

/// The stack layout used by `VAEncMiscParameterBuffer` submissions.
#[repr(C)]
pub(crate) struct MiscEncParamBuffer<T> {
	hdr: bindings::VAEncMiscParameterBuffer,
	pub(crate) value: T,
}

impl<T> MiscEncParamBuffer<T> {
	pub(crate) fn new(type_: bindings::VAEncMiscParameterType::Type, value: T) -> Self {
		Self {
			hdr: bindings::VAEncMiscParameterBuffer {
				type_,
				data: Default::default(),
			},
			value,
		}
	}
}

/// Wrapper type representing a buffer created with `VAEncCodedBufferType`.
pub struct EncCodedBuffer(Buffer);

impl EncCodedBuffer {
	pub(crate) fn new(context: Rc<Context>, size: usize) -> Result<Self, VaError> {
		Ok(Self(Buffer::create(
			context,
			bindings::VABufferType::VAEncCodedBufferType,
			std::ptr::null_mut(),
			size,
		)?))
	}

	pub fn id(&self) -> bindings::VABufferID {
		self.0.id
	}
}

/// One segment of a mapped coded buffer, borrowed from its [`MappedCodedBuffer`].
pub struct MappedCodedSegment<'s> {
	pub status: u32,
	pub buf: &'s [u8],
}

/// A `VAEncCodedBufferType` buffer mapped into our address space, unmapped on drop.
///
/// Borrows its buffer exclusively, so the buffer cannot be mapped twice at once, and lends
/// segments only for as long as it is borrowed itself, so none outlives the unmap.
pub struct MappedCodedBuffer<'p> {
	/// Each segment's status and bytes, valid while the buffer stays mapped.
	segments: Vec<(u32, *const u8, usize)>,
	buffer: &'p mut EncCodedBuffer,
}

impl<'p> MappedCodedBuffer<'p> {
	/// Map a 'VAEncCodedBufferType' buffer.
	pub fn new(buffer: &'p mut EncCodedBuffer) -> Result<Self, VaError> {
		let mut addr = std::ptr::null_mut();
		let display = buffer.0.context.display();
		// Safe because `buffer` is a valid coded buffer of `display`, and the exclusive borrow
		// means no other mapping of it is live.
		va_check(unsafe { display.api().vaMapBuffer(display.handle(), buffer.id(), &mut addr) })?;
		// From here on, drop unmaps the buffer, an early return included.
		let mut mapped = Self {
			segments: Vec::new(),
			buffer,
		};

		while !addr.is_null() {
			// Safe since a non-null `addr` is a segment libva mapped, valid while the buffer stays mapped.
			let segment: &bindings::VACodedBufferSegment = unsafe { &*(addr as *const bindings::VACodedBufferSegment) };

			// Lossless: the crate builds only for Linux, whose `usize` holds any `u32`.
			let size = segment.size as usize;
			if size != 0 && segment.buf.is_null() {
				return Err(VaError::status(bindings::VA_STATUS_ERROR_INVALID_BUFFER));
			}
			mapped.segments.push((segment.status, segment.buf as *const u8, size));

			addr = segment.next;
		}

		Ok(mapped)
	}

	/// Returns the iterator over segments
	pub fn iter(&self) -> impl Iterator<Item = MappedCodedSegment<'_>> + Clone {
		self.segments.iter().map(|&(status, data, size)| MappedCodedSegment {
			status,
			buf: match size {
				0 => &[],
				// Safe since libva maps `size` bytes at the non-null `data` until `self` drops,
				// and the slice borrows `self`.
				_ => unsafe { std::slice::from_raw_parts(data, size) },
			},
		})
	}
}

impl<'p> Drop for MappedCodedBuffer<'p> {
	fn drop(&mut self) {
		let display = self.buffer.0.context.display();
		// Safe because `new` mapped the buffer, and no segment borrowed from `self` outlives it.
		let status = va_check(unsafe { display.api().vaUnmapBuffer(display.handle(), self.buffer.id()) });

		if let Err(e) = status {
			error!("vaUnmapBuffer failed: {e}");
		}
	}
}

#[cfg(test)]
mod test;
