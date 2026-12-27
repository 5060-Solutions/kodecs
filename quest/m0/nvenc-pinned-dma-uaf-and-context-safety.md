# [S] Fix NVENC pinned-DMA UAF, multi-GPU context clobbering, and surface retirement (0.7.1)

## Goal

Ship a non-breaking `kodecs-nvenc 0.7.1` soundness and correctness patch fixing
the safe-Rust DMA use-after-free in `cuda::Buffer::upload`, multi-GPU CUDA
context clobbering in `decode::State::sequence`, `Mapped::drop` retirement,
delayed hardware retirement at `queue_depth > 1`, `Relaxed` retirement atomics,
and AV1 display-surface bounds introduced in `kodecs-nvenc 0.7.0`
([#639](https://github.com/moq-dev/kodecs/pull/639),
[#621](https://github.com/moq-dev/kodecs/pull/621)).

Non-goals: removing `Encoder::try_receive` or making any breaking `0.8.0` API
change (tracked separately in
[nvenc-remove-undocumented-polling.md](/quest/m1/nvenc-remove-undocumented-polling.md)),
removing `Buffer::drop`'s `wait_pending()` synchronization (which would let
`Lease::drop` recycle pooled GPU memory while an async download still reads it),
or adding DMA-BUF interop (abandoned in
[#675](https://github.com/moq-dev/kodecs/pull/675)).

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation and
review round 1):

- ✅ Ship these memory-safety and correctness fixes as a non-breaking `0.7.1`
  patch in `m0` so `0.7.0` users do not have to migrate to `0.8.0` to get the
  pinned-DMA UAF fix, and keep the breaking removal of `Encoder::try_receive`
  in a separate `m1` quest.
  - Rejected: bundling the P0 soundness fix into a breaking `0.8.0` release.

Implementation steps:

1. **Fix P0 safe-Rust DMA UAF in `cuda::Buffer::upload` with `Pinned::as_slice()`**:
   - In `kodecs-nvenc/src/cuda.rs:556-580`, `Buffer::upload(&mut self, nv12: &[u8])`
     accepts a `&[u8]` obtained safely from `Pinned::as_slice()`
     (`cuda.rs:272-277`). Because `cuMemcpy2DAsync` does *not* synchronously
     stage page-locked (`cuMemHostAlloc`) memory, a failed
     `self.synchronize(Stream::PER_THREAD)` retires `self` while leaving
     `Pinned` unretired — so `Pinned::drop` (`cuMemFreeHost`) or
     `Pinned::as_mut_slice()` races live GPU DMA.
   - Make `Buffer::upload` sound for both pageable and page-locked slices
     (e.g., use synchronous `cuMemcpy2D` after `self.wait_pending()?`, or detect
     pinned host memory via `cuPointerGetAttribute` and synchronize/handle
     failure soundly — verifying on a real CUDA driver that synchronous
     `cuMemcpy2D` does not return before pinned H2D DMA completes, or rejecting
     with a clean error if a driver guarantee cannot be established). Add mock
     failure-injection tests covering `Pinned::as_slice()` passed to
     `Buffer::upload` when sync fails, verified under Miri.

2. **Fix multi-GPU context clobbering, `Mapped::drop` retirement, and `queue_depth > 1` safety**:
   - In `kodecs-nvenc/src/decode/state.rs:164-184, 319-329`, re-bind `self.device`
     after `self.release()` (before `caps::check`, `idle.reconfigure`, or any
     subsequent NVDEC callback) so evicting a pooled idle decoder belonging to
     another GPU in `pool.give(...)` cannot leave the wrong CUDA context current
     and poison `static CAPS` or submit work to the wrong GPU.
   - In `kodecs-nvenc/src/decode/hardware.rs:355-363`, share an `Arc<AtomicBool>`
     retirement flag between `Hardware` and `Mapped` so `Mapped::drop` marks the
     decoder retired when `device.bind()` fails (skipping `cuvidUnmapVideoFrame`),
     and propagate caller-side `PendingCopy` `cuEventSynchronize` failures to
     that same retirement flag so `decode()` immediately retires the damaged
     decoder instead of submitting up to `queue_depth - 1` more pictures.
   - Upgrade `Memory::is_retired` (`cuda.rs:353`) and `Buffer::retire`
     (`cuda.rs:709`) from `Ordering::Relaxed` to `Ordering::Acquire` /
     `Ordering::Release` to match `PendingCopy` and `Pinned::check_usable`.
   - Keep `Buffer::drop` waiting on `self.wait_pending()` (`cuda.rs:791-795`)
     so `Lease::drop` (`cuda.rs:969-980`) never recycles pooled device memory
     while an async `download_pinned` on `Stream::PER_THREAD` still reads it.
   - Check `index < surfaces` in `State::display` (`decode/state.rs:283-286`)
     for `Codec::Av1` as well, and preserve structured `cuda::Error` in
     `Encoder::check_input` (`encode.rs:495-497`) instead of stringifying into
     `encode::Error::Invalid`.

3. **Verification**:
   - Add mock unit tests for `Buffer::upload(pinned.as_slice()?)` sync failure,
     multi-GPU pool eviction context preservation, `Mapped::drop` bind-failure
     retirement, and caller-side sync-failure immediate retirement at
     `queue_depth > 1`.
   - Run `nix develop --command just ci`, `just miri kodecs-nvenc`, and
     `just nvidia` on a real NVIDIA GPU.
   - Attribute culprits with `quest pr caused-by`:
     [#639](https://github.com/moq-dev/kodecs/pull/639) (severity `high`) and
     [#621](https://github.com/moq-dev/kodecs/pull/621) (AV1 `State::display`
     bounds check, severity `low`).

## Hosts

- linux - run `just miri kodecs-nvenc` and real-GPU `just nvidia` verification.

## Related

- [Remove undocumented NVENC polling and Encoder::try_receive (0.8.0)](/quest/m1/nvenc-remove-undocumented-polling.md) - follows in `m1` once `0.7.1` ships the soundness fixes
