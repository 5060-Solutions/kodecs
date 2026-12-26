//! An open NVENC session and the driver calls [`Encoder`](super::Encoder) makes on it.

use std::{
	ffi::{c_char, c_int, c_void, CStr},
	ptr, slice,
	sync::{Arc, Mutex},
};

use super::{api::EncodeAPI, Error};
use crate::{
	cuda::{self, Device},
	result::StatusExt,
	sys::nvEncodeAPI::{
		GUID, NVENCAPI_VERSION, NVENCSTATUS, NV_ENC_BUFFER_FORMAT, NV_ENC_CAPS, NV_ENC_CAPS_PARAM,
		NV_ENC_CAPS_PARAM_VER, NV_ENC_CONFIG, NV_ENC_CONFIG_VER, NV_ENC_CREATE_BITSTREAM_BUFFER,
		NV_ENC_CREATE_BITSTREAM_BUFFER_VER, NV_ENC_DEVICE_TYPE, NV_ENC_INITIALIZE_PARAMS, NV_ENC_INPUT_RESOURCE_TYPE,
		NV_ENC_LOCK_BITSTREAM, NV_ENC_LOCK_BITSTREAM_VER, NV_ENC_MAP_INPUT_RESOURCE, NV_ENC_MAP_INPUT_RESOURCE_VER,
		NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS, NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER, NV_ENC_PIC_TYPE,
		NV_ENC_PRESET_CONFIG, NV_ENC_PRESET_CONFIG_VER, NV_ENC_REGISTER_RESOURCE, NV_ENC_REGISTER_RESOURCE_VER,
		NV_ENC_TUNING_INFO,
	},
	EncodeError, ErrorKind,
};

/// [`NV_ENC_LOCK_BITSTREAM::hwEncodeStatus`] of a picture the GPU has not started, is encoding, and
/// has finished.
///
/// The header calls it an interface status, but it is no [`NVENCSTATUS`]: a lock that does not wait
/// succeeds for an unfinished picture too, and only this tells. Driver 580.196.07 on an RTX 3070 Ti
/// counts each picture of a full queue from 0 to 2 in order, given `enableSubFrameWrite`. The next lock
/// after 2 reports 0 again.
pub(super) const QUEUED: u32 = 0;
pub(super) const ENCODING: u32 = 1;
pub(super) const FINISHED: u32 = 2;

/// A failed driver call.
#[derive(Debug, Clone)]
pub(super) struct Failure {
	pub(super) call: &'static str,
	pub(super) error: EncodeError,
}

impl From<Failure> for Error {
	fn from(Failure { call, error }: Failure) -> Self {
		Self::Call { call, error }
	}
}

/// Copy the driver's message, which is null or empty when it has none.
///
/// # Safety
///
/// A non-null `message` must point at a NUL-terminated string that outlives the call.
unsafe fn message(message: *const c_char) -> Option<String> {
	if message.is_null() {
		return None;
	}
	// SAFETY: the caller vouches for the string.
	let message = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();
	Some(message).filter(|message| !message.is_empty())
}

/// An encode session. Dropping it destroys it, now or once no other session is open.
pub(super) struct Session {
	raw: *mut c_void,
	pub(super) api: &'static EncodeAPI,
	/// The session runs in its context.
	pub(super) device: Arc<dyn Device>,
	role: Role,
}

/// What a session is to the driver's worker, which [`Sessions`] is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
	/// It is not initialized, so the worker does not know it.
	Opened,
	/// It was initialized while no other was, so the worker reads it.
	Starter,
	/// It was initialized beside others.
	Follower,
}

/// The sessions initialized in this process.
///
/// Initializing the first makes the driver start a libnvcuvid worker, which reads that session about a
/// second later. On driver 580.196.07 it does so even after the session is destroyed, if another is
/// initialized by then (#493). So a starter dropped before the others is parked, and destroyed after
/// them. Destroying the last one is safe at any time, even if another opens right after. One that is
/// only opened, or that the driver refuses to initialize, starts no worker and is none of its business,
/// even if it was opened first.
///
/// Holding the lock while initializing and destroying keeps this order the driver's own.
struct Sessions {
	/// Those not yet dropped.
	live: usize,
	/// The starter, once dropped before the others.
	parked: Option<Parked>,
}

/// A flushed session with nothing left to do but destroy it.
struct Parked {
	raw: *mut c_void,
	api: &'static EncodeAPI,
	/// Keeps the context the session runs in.
	_device: Arc<dyn Device>,
}

// SAFETY: a session may be used from any one thread at a time, and `NvEncDestroyEncoder` needs no
// context current. The thread that parked it is done with it, and whoever takes it out holds the
// lock and only destroys it. The function table and the device are `Sync`.
unsafe impl Send for Parked {}

impl Sessions {
	const NONE: Self = Self { live: 0, parked: None };

	/// Run `f` with every other open, initialization, and destroy held off.
	#[cfg(not(test))]
	fn with<R>(f: impl FnOnce(&mut Self) -> R) -> R {
		static SESSIONS: Mutex<Sessions> = Mutex::new(Sessions::NONE);
		f(&mut cuda::lock(&SESSIONS))
	}

	/// Each unit test's thread has a mock driver of its own, so it has its own sessions too. The
	/// ones on the real driver take turns, each with a single session.
	#[cfg(test)]
	fn with<R>(f: impl FnOnce(&mut Self) -> R) -> R {
		thread_local! {
			static SESSIONS: Mutex<Sessions> = const { Mutex::new(Sessions::NONE) };
		}
		SESSIONS.with(|sessions| f(&mut cuda::lock(sessions)))
	}
}

impl Session {
	pub(super) fn open(api: &'static EncodeAPI, device: Arc<dyn Device>) -> Result<Self, Failure> {
		let mut params = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS {
			version: NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER,
			deviceType: NV_ENC_DEVICE_TYPE::NV_ENC_DEVICE_TYPE_CUDA,
			apiVersion: NVENCAPI_VERSION,
			device: device.context().cast(),
			..Default::default()
		};
		Sessions::with(|_| {
			let mut raw = ptr::null_mut();
			// SAFETY: `device` keeps the context for the session, and the driver uses both pointers only
			// during the call.
			let opened = unsafe { (api.open_encode_session_ex)(&mut params, &mut raw) }.result();
			let error = match opened {
				Ok(()) => {
					return Ok(Self {
						raw,
						api,
						device,
						role: Role::Opened,
					});
				}
				// NVENC wants whatever a failed open left behind destroyed.
				Err(error) if raw.is_null() => error,
				// SAFETY: the driver handed out `raw`, and nothing else uses it.
				Err(error) => match unsafe { (api.destroy_encoder)(raw) }.result() {
					Ok(()) => error,
					Err(cleanup) => error.with_cleanup(cleanup),
				},
			};
			Err(Failure {
				call: "NvEncOpenEncodeSessionEx",
				error,
			})
		})
	}

	/// Set the session up to encode, once.
	///
	/// # Safety
	///
	/// `params` must point at live settings.
	pub(super) unsafe fn initialize(&mut self, params: &mut NV_ENC_INITIALIZE_PARAMS) -> Result<(), Failure> {
		debug_assert!(self.role == Role::Opened, "initialized twice");
		Sessions::with(|sessions| {
			// SAFETY: the session is open, and the caller vouches for `params`.
			self.check("NvEncInitializeEncoder", unsafe {
				(self.api.initialize_encoder)(self.raw, params)
			})?;
			self.role = match sessions.live {
				0 => Role::Starter,
				_ => Role::Follower,
			};
			sessions.live += 1;
			Ok(())
		})
	}

	/// The handle every call takes.
	pub(super) fn raw(&self) -> *mut c_void {
		self.raw
	}

	/// Fail with `call`'s name and the driver's reason unless it succeeded.
	pub(super) fn check(&self, call: &'static str, status: NVENCSTATUS) -> Result<(), Failure> {
		status.result().map_err(|error| {
			let error = match error.kind() {
				// The kind says it all, and the message may be an earlier error's.
				ErrorKind::LockBusy | ErrorKind::EncoderBusy | ErrorKind::NeedMoreInput | ErrorKind::OutOfMemory => {
					error
				}
				// SAFETY: the session is open, and its message lasts until the next call on it.
				_ => error.with_string(unsafe { message((self.api.get_last_error_string)(self.raw)) }),
			};
			Failure { call, error }
		})
	}

	pub(super) fn caps(&self, codec: GUID, cap: NV_ENC_CAPS) -> Result<c_int, Failure> {
		let mut param = NV_ENC_CAPS_PARAM {
			version: NV_ENC_CAPS_PARAM_VER,
			capsToQuery: cap,
			..Default::default()
		};
		let mut value = 0;
		// SAFETY: the session is open, and the driver uses both pointers only during the call.
		self.check("NvEncGetEncodeCaps", unsafe {
			(self.api.get_encode_caps)(self.raw, codec, &mut param, &mut value)
		})?;
		Ok(value)
	}

	/// The driver's settings for a codec, preset, and tuning.
	pub(super) fn preset(
		&self,
		codec: GUID,
		preset: GUID,
		tuning: NV_ENC_TUNING_INFO,
	) -> Result<Box<NV_ENC_CONFIG>, Failure> {
		let mut params = Box::new(NV_ENC_PRESET_CONFIG {
			version: NV_ENC_PRESET_CONFIG_VER,
			presetCfg: NV_ENC_CONFIG {
				version: NV_ENC_CONFIG_VER,
				..Default::default()
			},
			..Default::default()
		});
		// SAFETY: the session is open, and the driver uses `params` only during the call.
		self.check("NvEncGetEncodePresetConfigEx", unsafe {
			(self.api.get_encode_preset_config_ex)(self.raw, codec, preset, tuning, &mut *params)
		})?;
		Ok(Box::new(params.presetCfg))
	}

	pub(super) fn create_output(&self) -> Result<*mut c_void, Failure> {
		let mut params = NV_ENC_CREATE_BITSTREAM_BUFFER {
			version: NV_ENC_CREATE_BITSTREAM_BUFFER_VER,
			..Default::default()
		};
		// SAFETY: the session is open, and the driver uses `params` only during the call.
		self.check("NvEncCreateBitstreamBuffer", unsafe {
			(self.api.create_bitstream_buffer)(self.raw, &mut params)
		})?;
		Ok(params.bitstreamBuffer)
	}

	/// Whether the GPU has finished the picture in `output`, so that [`read`](Self::read) hardly waits.
	///
	/// Only that call may read the bytes. Driver 580.196.07 can report a picture finished a few
	/// microseconds before the last of them arrive: on an RTX 3070 Ti, polling alone read the end of 58
	/// of 44,871 pictures too early, and a lock that waits after polling read none of 43,710 so.
	///
	/// # Safety
	///
	/// As [`read`](Self::read), on a session opened with `enableSubFrameWrite`.
	pub(super) unsafe fn is_finished(&self, output: *mut c_void) -> Result<bool, Failure> {
		// SAFETY: the caller vouches for `output`.
		let lock = match unsafe { self.lock(output, false) } {
			Ok(lock) => lock,
			// Documented for a lock that does not wait, though that driver locks every time.
			Err(failure) if failure.error.kind() == ErrorKind::LockBusy => return Ok(false),
			Err(failure) => return Err(failure),
		};
		// SAFETY: `output` was just locked, and nothing refers to its bytes.
		unsafe { self.unlock(output) }?;
		match lock.hwEncodeStatus {
			QUEUED | ENCODING => Ok(false),
			FINISHED => Ok(true),
			status => Err(Failure {
				call: "NvEncLockBitstream",
				error: EncodeError::new(
					ErrorKind::Generic,
					Some(format!("the picture has an unknown status of {status}")),
				),
			}),
		}
	}

	/// Wait for the picture the driver is encoding into `output`, append its bytes to `data`, and return
	/// its type. A failure leaves `data` alone.
	///
	/// # Safety
	///
	/// `output` must come from [`create_output`](Self::create_output) on this session, and hold a
	/// picture the driver accepted and this has not returned yet.
	pub(super) unsafe fn read(&self, output: *mut c_void, data: &mut Vec<u8>) -> Result<NV_ENC_PIC_TYPE, Failure> {
		// SAFETY: the caller vouches for `output`.
		let lock = unsafe { self.lock(output, true) }?;
		let (bytes, len) = (lock.bitstreamBufferPtr.cast::<u8>(), lock.bitstreamSizeInBytes as usize);
		let start = data.len();
		let picture = match len {
			// An empty output may come with a null address, which a slice must not hold.
			0 => Ok(lock.pictureType),
			_ if bytes.is_null() => Err(Failure {
				call: "NvEncLockBitstream",
				error: EncodeError::new(ErrorKind::InvalidPtr, Some("the picture is at a null address".into())),
			}),
			_ => {
				// SAFETY: the driver keeps `len` bytes there until the unlock below.
				data.extend_from_slice(unsafe { slice::from_raw_parts(bytes, len) });
				Ok(lock.pictureType)
			}
		};
		// SAFETY: `output` was locked above, and nothing refers to its bytes any more.
		unsafe { self.unlock(output) }.inspect_err(|_| data.truncate(start))?;
		picture
	}

	/// # Safety
	///
	/// `output` must belong to this session.
	unsafe fn lock(&self, output: *mut c_void, wait: bool) -> Result<NV_ENC_LOCK_BITSTREAM, Failure> {
		let mut lock = NV_ENC_LOCK_BITSTREAM {
			version: NV_ENC_LOCK_BITSTREAM_VER,
			outputBitstream: output,
			..Default::default()
		};
		lock.set_doNotWait((!wait).into());
		// SAFETY: the session is open, and the caller vouches for `output`.
		self.check("NvEncLockBitstream", unsafe {
			(self.api.lock_bitstream)(self.raw, &mut lock)
		})?;
		Ok(lock)
	}

	/// # Safety
	///
	/// `output` must be locked, and nothing may use its bytes again.
	unsafe fn unlock(&self, output: *mut c_void) -> Result<(), Failure> {
		// SAFETY: the session is open, and the caller vouches for `output`.
		self.check("NvEncUnlockBitstream", unsafe {
			(self.api.unlock_bitstream)(self.raw, output)
		})
	}

	/// Register `buffer` as an input of pictures `width` pixels wide.
	///
	/// # Safety
	///
	/// `buffer` must be in this session's context, and its memory must last until
	/// [`unregister`](Self::unregister) succeeds.
	pub(super) unsafe fn register(&self, buffer: &cuda::Buffer, width: u32) -> Result<*mut c_void, Failure> {
		let mut params = NV_ENC_REGISTER_RESOURCE {
			version: NV_ENC_REGISTER_RESOURCE_VER,
			resourceType: NV_ENC_INPUT_RESOURCE_TYPE::NV_ENC_INPUT_RESOURCE_TYPE_CUDADEVICEPTR,
			width,
			// NVENC looks for the chroma after this many rows, and encodes only the session's.
			height: buffer.height(),
			pitch: buffer.pitch(),
			resourceToRegister: ptr::without_provenance_mut(buffer.address_raw() as usize),
			bufferFormat: NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12,
			..Default::default()
		};
		// SAFETY: the session is open, and the caller vouches for the memory.
		self.check("NvEncRegisterResource", unsafe {
			(self.api.register_resource)(self.raw, &mut params)
		})?;
		Ok(params.registeredResource)
	}

	/// # Safety
	///
	/// `registered` must come from [`register`](Self::register) on this session, not be mapped, and
	/// never be used again.
	pub(super) unsafe fn unregister(&self, registered: *mut c_void) -> Result<(), Failure> {
		// SAFETY: the session is open, and the caller gives the registration up.
		self.check("NvEncUnregisterResource", unsafe {
			(self.api.unregister_resource)(self.raw, registered)
		})
	}

	/// Let the driver read an input, once CUDA work on the default stream finishes.
	///
	/// # Safety
	///
	/// `registered` must come from [`register`](Self::register) on this session, and nothing may
	/// write its memory until [`unmap`](Self::unmap) succeeds.
	pub(super) unsafe fn map(&self, registered: *mut c_void) -> Result<*mut c_void, Failure> {
		let mut params = NV_ENC_MAP_INPUT_RESOURCE {
			version: NV_ENC_MAP_INPUT_RESOURCE_VER,
			registeredResource: registered,
			..Default::default()
		};
		// SAFETY: the session is open and `registered` belongs to it.
		self.check("NvEncMapInputResource", unsafe {
			(self.api.map_input_resource)(self.raw, &mut params)
		})?;
		Ok(params.mappedResource)
	}

	/// # Safety
	///
	/// `mapped` must come from [`map`](Self::map) on this session, and never be used again.
	pub(super) unsafe fn unmap(&self, mapped: *mut c_void) -> Result<(), Failure> {
		// SAFETY: the session is open, and the caller gives the mapping up.
		self.check("NvEncUnmapInputResource", unsafe {
			(self.api.unmap_input_resource)(self.raw, mapped)
		})
	}
}

impl Drop for Session {
	fn drop(&mut self) {
		Sessions::with(|sessions| {
			if self.role != Role::Opened {
				sessions.live -= 1;
			}
			if self.role == Role::Starter && sessions.live > 0 {
				sessions.parked = Some(Parked {
					raw: self.raw,
					api: self.api,
					_device: self.device.clone(),
				});
				return;
			}
			// SAFETY: nothing uses the session again.
			unsafe { (self.api.destroy_encoder)(self.raw) };
			if sessions.live == 0 {
				if let Some(parked) = sessions.parked.take() {
					// SAFETY: its encoder is gone, and nothing uses the session again.
					unsafe { (parked.api.destroy_encoder)(parked.raw) };
				}
			}
		});
	}
}
