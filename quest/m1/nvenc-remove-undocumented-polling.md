# [S] Remove undocumented NVENC polling and Encoder::try_receive (0.8.0)

## Goal

Remove `Encoder::try_receive`, `enableSubFrameWrite`, and the reverse-engineered
`hwEncodeStatus` polling path from `kodecs-nvenc` (breaking `0.8.0` change) so
`kodecs-nvenc` depends only on documented NVENC APIs and `queue_depth > 1`
sessions keep multi-NVENC split encoding on multi-engine GPUs.

Non-goals: shipping memory-safety fixes in this breaking release (already split
into the non-breaking `0.7.1` patch
[nvenc-pinned-dma-uaf-and-context-safety.md](/quest/m0/nvenc-pinned-dma-uaf-and-context-safety.md)),
adding a background worker thread to emulate non-blocking receive, or removing
`kodecs-vaapi`'s documented `vaQuerySurfaceStatus`-based `try_receive`.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation and
review round 1 — explicitly overriding the 2026-12-25 `try_receive` decision
from the deleted `quest/m2/hw-async-pipeline/nvenc.md` in
[#639](https://github.com/moq-dev/kodecs/pull/639)):

- ✅ Delete `Encoder::try_receive`, `Session::is_finished`, and
  `enableSubFrameWrite` in a breaking `0.8.0` release, overriding the
  2026-12-25 decision that included `try_receive` for parity with
  `kodecs-vaapi` and `moq-video`'s `Backend`.
  - Why: While `encode.rs:209-210` enables `enableSubFrameWrite` only when
    `queue_depth > 1` and `NV_ENC_CAPS_SUPPORT_SUBFRAME_READBACK > 0` (and
    `encode/config.rs:372-374` documents that split-frame H.265 encoding is
    given up for `queue_depth > 1`), Linux CUDA NVENC has no documented
    non-blocking bitstream completion API (`nvEncodeAPI.h` only documents
    Windows `completionEvent` or blocking `NvEncLockBitstream`). Polling relies
    on three undocumented, reverse-engineered `hwEncodeStatus` constants
    (`QUEUED = 0`, `ENCODING = 1`, `FINISHED = 2`, observed on driver
    `580.196.07`) plus an empirical double-lock workaround (`session.rs:263-265`,
    *"polling alone read the end of 58 of 44,871 pictures too early"*). On
    another driver/GPU where a finished lock reports `0` (`NV_ENC_SUCCESS`),
    `try_receive()` livelocks forever; on any value `> 2`, it destroys the
    encoder session and leaks every in-flight GPU buffer.
  - What `moq-video` ([moq-dev/moq#13809](https://github.com/moq-dev/moq/issues/13809))
    uses instead: `moq-video` pipelines `queue_depth > 1` frames with `submit()`
    and drains completed pictures via blocking `Encoder::receive(&mut out)` on
    its dedicated encode thread (keeping multi-NVENC split encoding intact at
    `queue_depth > 1` and matching the bounded-ring model without polling).
  - Rejected: keeping `Encoder::try_receive` and only softening unknown
    `hwEncodeStatus` handling (retains undocumented magic constants and the
    double-lock race workaround in the public API).
  - Rejected: making `enableSubFrameWrite` opt-in on `encode::Config` (same
    undocumented status-value hazard behind a config flag).

Implementation steps:

1. **Remove undocumented polling and `Encoder::try_receive` (`feat(nvenc)!:`)**:
   - Remove `Encoder::try_receive` (`kodecs-nvenc/src/encode.rs:405-415`),
     `Session::is_finished`, and the `QUEUED` / `ENCODING` / `FINISHED`
     constants (`kodecs-nvenc/src/encode/session.rs:25-35, 261-290`).
   - Remove `polls`, `NV_ENC_CAPS_SUPPORT_SUBFRAME_READBACK` probing, and
     `params.set_enableSubFrameWrite(...)` (`kodecs-nvenc/src/encode.rs:209-212, 606-610`).
   - Update `kodecs-nvenc/src/encode/config.rs:372-374`,
     `kodecs-nvenc/MIGRATE.md` (`0.7 -> 0.8`), `kodecs-nvenc/README.md`, and
     `kodecs-nvenc/src/encode/test.rs`.

2. **Verification**:
   - Run `nix develop --command just ci`, `just miri kodecs-nvenc`, and
     `just nvidia` on a real NVIDIA GPU (verifying `queue_depth > 1` pipelining
     with `submit` + `receive` + `flush`).
   - Attribute culprit with `quest pr caused-by`:
     [#639](https://github.com/moq-dev/kodecs/pull/639) (severity `medium`).

## Hosts

- linux - run `just miri kodecs-nvenc` and real-GPU `just nvidia` verification.

## Related

- [Fix NVENC pinned-DMA UAF, multi-GPU context clobbering, and surface retirement (0.7.1)](/quest/m0/nvenc-pinned-dma-uaf-and-context-safety.md) - ships the non-breaking `0.7.1` soundness patch ahead of this breaking `0.8.0` cleanup
