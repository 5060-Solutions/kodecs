# [M] Verify kodecs-v4l m2m codecs on real V4L2 hardware and document driver status

## Goal

Validate `kodecs-v4l::m2m` stateful memory-to-memory H.264 encoding and
decoding on real Linux V4L2 hardware (closing the gap noted in
`kodecs-v4l/README.md` where only virtual `vicodec` FWHT and mocks have run),
fix any driver-interoperability bugs uncovered in bitrate/keyframe/H.264
controls, non-zero crop, damaged-frame flags, `Encoder::resume` /
`Decoder::resume`, or multi-planar/`data_offset` negotiation where supported by
the driver, add hardware-gated `#[ignore = "requires ..."]` tests that fail
loud when hardware is missing, and keep `kodecs-v4l::m2m` public with explicit
non-breaking hardware-status documentation.

Non-goals: breaking `kodecs-v4l`'s public API by hiding `m2m` behind a new
opt-in Cargo feature, supporting stateless V4L2 request-API decoders (e.g.
Hantro/Cedrus), or running hardware-dependent tests in the merge queue.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit):

- ✅ Keep `kodecs-v4l::m2m` public (non-breaking) with explicit
  hardware-verification warnings in crate docs/`README.md`, and track real
  hardware verification on a stateful V4L2 m2m board (rejected: breaking
  `0.5.0` feature-gating `m2m` behind `experimental-m2m`).

Implementation steps once real V4L2 stateful m2m hardware is available:

1. **Exercise every `vicodec`-uncovered path on real hardware**:
   - Run H.264 stateful encode and decode on a real stateful V4L2 m2m driver
     (such as Raspberry Pi 4 `bcm2835-codec` or Qualcomm Venus; avoid stateless
     request-API drivers like Hantro/rkvdec/Cedrus) covering:
     - `NV12` capture and output buffer negotiation (plus multi-planar `NM12`
       and non-zero `data_offset` where the attached driver exposes them; when
       a single-plane driver like `bcm2835-codec` does not, continue relying on
       `vivid` which already covers both per `kodecs-v4l/README.md:35-36`).
     - Live bitrate, forced-keyframe, and H.264 profile/level controls
       (`kodecs-v4l/src/control.rs`).
     - Non-top-left selection crops (`VIDIOC_G_SELECTION`), dynamic resolution
       changes (`V4L2_EVENT_SOURCE_CHANGE`), and damaged-frame flags
       (`V4L2_BUF_FLAG_ERROR`).
     - Full drain (`VIDIOC_ENCODER_CMD` / `VIDIOC_DECODER_CMD` `STOP`) followed
       by `Encoder::resume` / `Decoder::resume` delivering post-drain frames
       (which `vicodec` drops through at least Linux 7.3).
   - Compare decoded H.264 frames against `kodecs-h264::Decoder` and verify
     encoded H.264 streams decode cleanly in `kodecs-h264::Decoder`.
2. **Fix driver-compatibility bugs and add hardware tests**:
   - Fix any ioctl ordering, plane-length, `bytesused`, event-subscription, or
     drain/resume issues surfaced by real drivers, keeping `vicodec`, `vivid`,
     and mock tests (`just v4l2`, `just miri kodecs-v4l`, `just sanitize`)
     green.
   - Add `#[ignore = "requires V4L2 stateful H.264 m2m hardware"]` integration
     tests that fail loudly (never return early) when no stateful H.264 m2m
     device node is present, plus a `just` recipe if helpful.
3. **Update docs and hardware matrix**:
   - Update `kodecs-v4l/README.md`, `kodecs-v4l/src/lib.rs`, and
     `kodecs-v4l/src/m2m/mod.rs` with the exact tested board, kernel version,
     driver name, verified capabilities, and remaining limitations.
   - Verify with `nix develop --command just ci`, `just miri kodecs-v4l`,
     `just v4l2`, and `just semver`.

## Hosts

- linux - requires a Linux board exposing a stateful V4L2 H.264 m2m driver alongside x86-64/ARM64 Linux `just ci` and `just v4l2`

## Waiting

- Maintainer (PC): provision or attach a Linux board with a real stateful V4L2
  H.264 m2m codec driver (e.g. Raspberry Pi 4 `bcm2835-codec` or Qualcomm
  Venus, paired with `moq-dev/moq`'s `quest/parked/v4l2-m2m-device.md`). Verify
  readiness by running `v4l2-ctl -d /dev/videoN --all --list-formats --list-formats-out`
  on each candidate node and confirming stateful `H264` (not stateless `S264`)
  on the coded queue alongside a raw pixel format (`NV12`/`YU12`) on the raw
  queue.

## Related

- [moq-dev/moq](https://github.com/moq-dev/moq/blob/main/quest/parked/v4l2-m2m-device.md) - downstream Raspberry Pi 4 V4L2 m2m hardware validation
