//! The NVDEC decoder object behind a stream.

use core::ffi::{c_int, c_short, c_uint, c_ulong};
use std::{
	ptr,
	sync::{
		atomic::{AtomicBool, Ordering},
		Arc,
	},
};

use super::{ulong, Codec, Error};
use crate::{
	cuda::{self, check, Buffers, Device, Event, PendingCopy, Size, Stream},
	cuvid,
	sys::{
		cuviddec::{
			cudaVideoChromaFormat, cudaVideoCreateFlags, cudaVideoDeinterlaceMode, cudaVideoSurfaceFormat,
			CUvideodecoder, CUVIDDECODECREATEINFO, CUVIDPICPARAMS, CUVIDPROCPARAMS, CUVIDRECONFIGUREDECODERINFO,
		},
		nvcuvid::CUVIDPARSERDISPINFO,
	},
};

/// What a hardware decoder is created for and cannot change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Mode {
	pub codec: Codec,
	pub deinterlace: cudaVideoDeinterlaceMode,
}

/// The pictures a hardware decoder is configured for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Geometry {
	/// The size the bitstream codes.
	pub coded: Size,
	/// The part to display.
	pub crop: Rect,
	/// The whole output surface that part is scaled to.
	target: Rect,
}

/// A rectangle as the driver takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
	pub left: c_short,
	pub top: c_short,
	pub right: c_short,
	pub bottom: c_short,
}

impl Rect {
	/// The rectangle, or `None` when it does not lie within `bounds` or a side does not fit the
	/// driver's type.
	pub(super) fn within(bounds: Size, [left, top, right, bottom]: [c_int; 4]) -> Option<Self> {
		let ordered = left >= 0 && top >= 0 && left < right && top < bottom;
		if !ordered || right.unsigned_abs() > bounds.width || bottom.unsigned_abs() > bounds.height {
			return None;
		}
		Some(Self {
			left: left.try_into().ok()?,
			top: top.try_into().ok()?,
			right: right.try_into().ok()?,
			bottom: bottom.try_into().ok()?,
		})
	}

	/// All of a surface of `size`, or `None` when the driver's type cannot hold it.
	fn whole(size: Size) -> Option<Self> {
		let side = |side: u32| c_int::try_from(side).ok();
		Self::within(size, [0, 0, side(size.width)?, side(size.height)?])
	}

	fn size(self) -> Size {
		let side = |from: c_short, to: c_short| u32::from(to.abs_diff(from));
		Size::new(side(self.left, self.right), side(self.top, self.bottom))
	}
}

impl Geometry {
	/// Decode whole `coded` pictures, cropped to `crop` and scaled to `scale`, or left at the crop's
	/// size, less an odd last row or column, which NV12 cannot hold.
	pub(super) fn new(coded: Size, crop: [c_int; 4], scale: Option<Size>) -> Result<Self, Error> {
		let invalid = || Error::Unsupported(format!("a display area of {crop:?} in a {coded} picture"));
		let mut crop = Rect::within(coded, crop).ok_or_else(invalid)?;
		let target = match scale {
			Some(scale) => check_scale(scale)?,
			None => {
				let size = crop.size();
				crop.right -= (size.width % 2) as c_short;
				crop.bottom -= (size.height % 2) as c_short;
				check_scale(crop.size()).map_err(|_| invalid())?
			}
		};
		Ok(Self { coded, crop, target })
	}

	/// The size of the pictures that come out.
	pub(super) fn output(self) -> Size {
		self.target.size()
	}
}

/// The output surface for pictures scaled to `size`, refused when NV12 or the driver cannot hold it.
pub(super) fn check_scale(size: Size) -> Result<Rect, cuda::Error> {
	size.check_nv12()?;
	Rect::whole(size).ok_or_else(|| cuda::Error::Invalid(format!("NVDEC cannot scale to {size}")))
}

/// An NVDEC decoder object and the copies out of it.
pub(super) struct Hardware {
	object: Arc<Object>,
	pub mode: Mode,
	/// The largest coded picture it can be reconfigured for.
	max: Size,
	/// The decode surfaces it was created with, which the parser cycles through.
	pub surfaces: c_int,
	/// The copies not known to be done, oldest first, with the decode surface each one reads. Each
	/// keeps an output surface mapped.
	pending: Vec<(usize, Arc<PendingCopy>)>,
	/// The most copies in flight.
	queue_depth: usize,
}

/// The driver's decoder, destroyed once nothing maps a surface of it. A surface leaked with a copy
/// that failed leaks it too.
struct Object {
	api: &'static cuvid::Api,
	device: Arc<dyn Device>,
	raw: CUvideodecoder,
	/// A copy or unmap can fail on the thread that received the picture. Even other decode
	/// surfaces must stop using this decoder as soon as that happens.
	retired: Arc<AtomicBool>,
}

// SAFETY: a decoder object belongs to its CUDA context, not to a thread, and every call on it binds
// that context first. Only the parser is confined to a thread.
unsafe impl Send for Object {}
// SAFETY: the owner of the [`Hardware`] makes every call but the unmaps, which the driver takes from
// any thread.
unsafe impl Sync for Object {}

impl Drop for Object {
	fn drop(&mut self) {
		if self.retired.load(Ordering::Acquire) {
			// A failed unmap or event wait leaves the driver owning the decoder and its
			// mapped surface. Destroying it here would race that work.
			return;
		}
		if self.device.bind().is_ok() {
			// SAFETY: the decoder is live, with nothing mapped, and nothing uses it again.
			unsafe { (self.api.destroy_decoder)(self.raw) };
		}
	}
}

impl Hardware {
	/// Create a decoder for `geometry`, with room to be reconfigured for pictures up to `max`.
	pub(super) fn new(
		api: &'static cuvid::Api,
		device: &Arc<dyn Device>,
		mode: Mode,
		geometry: Geometry,
		max: Size,
		surfaces: c_int,
		queue_depth: usize,
	) -> Result<Self, cuda::Error> {
		let Geometry { coded, crop, target } = geometry;
		let output = geometry.output();
		let mut info = CUVIDDECODECREATEINFO {
			ulWidth: ulong(coded.width),
			ulHeight: ulong(coded.height),
			ulNumDecodeSurfaces: surfaces as c_ulong,
			CodecType: mode.codec.raw(),
			ChromaFormat: cudaVideoChromaFormat::cudaVideoChromaFormat_420,
			ulCreationFlags: ulong(cudaVideoCreateFlags::cudaVideoCreate_PreferCUVID.0),
			bitDepthMinus8: 0,
			ulMaxWidth: ulong(max.width),
			ulMaxHeight: ulong(max.height),
			OutputFormat: cudaVideoSurfaceFormat::cudaVideoSurfaceFormat_NV12,
			DeinterlaceMode: mode.deinterlace,
			ulTargetWidth: ulong(output.width),
			ulTargetHeight: ulong(output.height),
			// Keep one output surface available for decode while up to
			// `queue_depth` mapped copies are still in flight.
			ulNumOutputSurfaces: c_ulong::try_from(queue_depth + 1).expect("bounded queue depth fits C unsigned long"),
			..Default::default()
		};
		info.display_area.left = crop.left;
		info.display_area.top = crop.top;
		info.display_area.right = crop.right;
		info.display_area.bottom = crop.bottom;
		info.target_rect.right = target.right;
		info.target_rect.bottom = target.bottom;

		device.bind()?;
		let mut raw = ptr::null_mut();
		// SAFETY: `info` is initialized and the context is current.
		check("cuvidCreateDecoder", unsafe {
			(api.create_decoder)(&mut raw, &mut info)
		})?;
		Ok(Self {
			object: Arc::new(Object {
				api,
				device: device.clone(),
				raw,
				retired: Arc::default(),
			}),
			mode,
			max,
			surfaces,
			pending: Vec::with_capacity(queue_depth),
			queue_depth,
		})
	}

	pub(super) fn is_retired(&self) -> bool {
		self.object.retired.load(Ordering::Acquire)
	}

	pub(super) fn check_usable(&self) -> Result<(), cuda::Error> {
		if self.is_retired() {
			return Err(cuda::Error::Invalid(
				"the decoder has a permanently mapped surface".into(),
			));
		}
		Ok(())
	}

	/// Whether [`Self::reconfigure`] can fit it to a stream.
	pub(super) fn fits(
		&self,
		device: &dyn Device,
		mode: Mode,
		coded: Size,
		surfaces: c_int,
		queue_depth: usize,
	) -> bool {
		self.object.device.context() == device.context()
			&& self.mode == mode
			&& self.queue_depth == queue_depth
			&& self.surfaces >= surfaces
			&& holds(self.max, coded)
	}

	/// Decode pictures of another `geometry`, which [`Self::fits`] accepted, from here on.
	///
	/// # Safety
	///
	/// The context must be current, and the parser in its sequence callback.
	pub(super) unsafe fn reconfigure(&mut self, geometry: Geometry) -> Result<(), cuda::Error> {
		self.drain()?;
		let Geometry { coded, crop, target } = geometry;
		let output = geometry.output();
		let mut info = CUVIDRECONFIGUREDECODERINFO {
			ulWidth: coded.width,
			ulHeight: coded.height,
			ulTargetWidth: output.width,
			ulTargetHeight: output.height,
			ulNumDecodeSurfaces: self.surfaces as c_uint,
			..Default::default()
		};
		info.display_area.left = crop.left;
		info.display_area.top = crop.top;
		info.display_area.right = crop.right;
		info.display_area.bottom = crop.bottom;
		info.target_rect.right = target.right;
		info.target_rect.bottom = target.bottom;
		// SAFETY: the decoder is live with nothing mapped, and the caller vouches for the rest.
		check("cuvidReconfigureDecoder", unsafe {
			(self.object.api.reconfigure_decoder)(self.object.raw, &mut info)
		})
	}

	/// Decode one picture into a surface.
	///
	/// # Safety
	///
	/// The context must be current, and `params` the parser's.
	pub(super) unsafe fn decode(&self, params: *mut CUVIDPICPARAMS) -> Result<(), cuda::Error> {
		// SAFETY: the decoder is live, and the caller vouches for the rest.
		check("cuvidDecodePicture", unsafe {
			(self.object.api.decode_picture)(self.object.raw, params)
		})
	}

	/// Queue a copy of the picture in decode surface `index` on `stream`, which its buffer waits for.
	///
	/// # Safety
	///
	/// The context must be current and own `stream`, `info` must be the parser's, and `buffers` must
	/// have the configured target size.
	pub(super) unsafe fn copy_out(
		&mut self,
		info: &CUVIDPARSERDISPINFO,
		index: usize,
		progressive: bool,
		buffers: &Buffers,
		stream: &Stream,
	) -> Result<cuda::Buffer, cuda::Error> {
		// Leave an output surface for this one, even if the caller holds on to every picture.
		self.complete_oldest(self.queue_depth - 1)?;
		let mut params = CUVIDPROCPARAMS {
			progressive_frame: progressive.into(),
			second_field: 0,
			top_field_first: info.top_field_first,
			// nvcuvid.h: -1 marks a field whose pair never came.
			unpaired_field: (info.repeat_first_field < 0).into(),
			output_stream: stream.raw().cast(),
			..Default::default()
		};
		// Output surfaces are few, so copy each picture out rather than lend it to the caller.
		let mut buffer = buffers.alloc()?;
		// Before the copy, so that nothing is running if this fails.
		let event = Event::new(&self.object.device)?;
		let (mut address, mut pitch) = (0, 0);
		// SAFETY: the decoder is live, and the caller vouches for the picture, context, and stream.
		check("cuvidMapVideoFrame", unsafe {
			(self.object.api.map_video_frame)(
				self.object.raw,
				info.picture_index,
				&mut address,
				&mut pitch,
				&mut params,
			)
		})?;
		let mapped = Mapped {
			object: self.object.clone(),
			address,
		};
		// SAFETY: the surface holds NV12 of the target size at this pitch. A refused copy never
		// runs, and otherwise the guard keeps both ends until it is done, or leaks them.
		let copy = unsafe {
			buffer.enqueue(address, pitch, stream.raw())?;
			let copy = buffer.guard(event, mapped, Some(&self.object.retired));
			copy.record(stream.raw())?;
			copy
		};
		buffer.set_pending(copy.clone());
		self.pending.push((index, copy));
		Ok(buffer)
	}

	/// Wait for every copy that reads decode surface `index`, before the parser reuses it. AV1 can
	/// show one picture several times.
	pub(super) fn wait_surface(&mut self, index: usize) -> Result<(), cuda::Error> {
		while let Some(position) = self.pending.iter().position(|(surface, _)| *surface == index) {
			self.complete(position)?;
		}
		// Another surface's copy may have failed on the caller's thread.
		self.check_usable()
	}

	/// Wait for every copy, so that no caller's picture keeps a surface mapped or the decoder alive.
	pub(super) fn drain(&mut self) -> Result<(), cuda::Error> {
		self.complete_oldest(0)
	}

	/// Wait for the oldest copies until at most `keep` are left.
	fn complete_oldest(&mut self, keep: usize) -> Result<(), cuda::Error> {
		while self.pending.len() > keep {
			self.complete(0)?;
		}
		// Even a successful wait may have failed to unmap its surface.
		self.check_usable()
	}

	fn complete(&mut self, position: usize) -> Result<(), cuda::Error> {
		let (_, copy) = self.pending.remove(position);
		copy.complete()
	}
}

/// A mapped output surface, unmapped on drop, even by a panic.
struct Mapped {
	object: Arc<Object>,
	address: u64,
}

impl Drop for Mapped {
	fn drop(&mut self) {
		let object = &self.object;
		// SAFETY: after a successful bind the context is current, the surface is mapped,
		// and its copy never ran or is done.
		if object.device.bind().is_err() || unsafe { (object.api.unmap_video_frame)(object.raw, self.address) }.0 != 0 {
			// Never reuse or destroy a decoder with an outstanding mapping.
			object.retired.store(true, Ordering::Release);
		}
	}
}

/// Whether a decoder created for pictures up to `max` has room for `coded` ones.
pub(super) fn holds(max: Size, coded: Size) -> bool {
	coded.width <= max.width && coded.height <= max.height
}
