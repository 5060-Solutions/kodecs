# [M] Spike: Native Rattle SIMD pixel-format conversion and CPU scaling crate (kodecs-yuv)

## Goal

Build and evaluate a clean-room, zero-dependency, proven native Rattle SIMD
spike crate `kodecs-yuv` covering `I420`/`NV12`/`YUYV` <-> `RGBA`/`BGRA`/`RGB`
color-space conversion (BT.601, BT.709, and BT.2020 in limited and full ranges)
and CPU planar/NV12 scaling behind a thin Rust API shell targeting native
(x86-64, ARM64 NEON) and `wasm32 +simd128` via `mir2rs`, with plain `.rs`
materialized in crates.io tarballs so downstream builds need no `snek` and no
network. Evaluate it in a draft PR against `moq-dev/moq`'s `rs/moq-video`
(benchmarking against `yuv 0.8.14`, `fast_image_resize 6`, and
`rs/moq-video/benches/convert.rs`) via an uncommitted `[patch.crates-io]`
override, report real speed, accuracy, binary/WASM size, and net dep/LOC
deletion, and pause at a `Maintainer:` keep/revise/drop verdict before merging
or publishing.

Non-goals: creating a monolithic `kodecs-media` umbrella crate or shared
`Frame<S>` / `Lease` / `Pool` / GPU interop types (already declined in
[#653](https://github.com/moq-dev/kodecs/issues/653) to avoid cross-crate
semver lockstep); forcing `kodecs-h264`, `kodecs-vaapi`, `kodecs-nvenc`, or
`kodecs-v4l` to depend on `kodecs-yuv`; GPU shaders or DMA-BUF import; or
publishing to crates.io before `moq-dev/moq`'s keep verdict.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit):

- ✅ Scope `kodecs-yuv` as a standalone native Rattle SIMD spike covering both
  pixel-format color conversion (`I420`/`NV12`/`YUYV` <-> `RGBA`/`BGRA`/`RGB`,
  BT.601/BT.709/BT.2020 full/limited) and CPU planar/NV12 scaling, benchmarked
  against `yuv 0.8` and `fast_image_resize 6` in `moq-video`, holding
  `release = false` in `.release-plz.toml` until a keep verdict (rejected:
  color-conversion-only scope; deferring the spike).

Implementation and evaluation steps:

1. **Proven native Rattle SIMD kernel core (`rattle/kodecs_yuv/`)**:
   - Write color-conversion and resampling kernels as `#![total]`,
     `#![never_panics]`, zero-`unsafe` `.rt` modules using fixed-point integer
     SIMD (`Simd<i16, N>` / `Simd<u8, N>` where appropriate) with
     `targets = ["host", "asan", "wasm32", "armv7", "simd"]` in `snek.toml`.
   - Cover the formats and matrices `moq-video` and `kodecs`'s codecs actually
     bridge:
     - Color conversion: `I420` / `NV12` / `YUYV` <-> `RGBA` / `BGRA` / `RGB`,
       plus `I420` <-> `NV12` chroma interleave/deinterleave, across BT.601,
       BT.709, and BT.2020 in both limited (studio) and full range, respecting
       arbitrary row strides and validating odd 4:2:0 / 4:2:2 dimensions loudly.
     - CPU scaling: separable bilinear and Lanczos/Catmull-Rom (or matching
       `fast_image_resize`'s default quality tier) scaling for 8-bit `I420` and
       `NV12` planes (including single-axis resizes such as `1920x1080 -> 640x1080`
       that `moq-video` falls back to CPU for), with caller-owned scratch/output
       buffers for zero per-frame allocations in steady state.
   - Keep handwritten Rust shell modules under per-module
     `#[forbid(unsafe_code)]`, isolate the generated `mir2rs` runtime, and
     document clearly in `README.md` what Rattle proves (bounds,
     overflow-freedom, termination on MIR) versus what is verified numerically
     against an exact `f64` reference.
2. **Offline packaging & release gating**:
   - Wire into workspace `Cargo.toml` and `llms.txt`, add `kodecs-yuv` with
     `release = false` in `.release-plz.toml` (not `publish = false` in
     `Cargo.toml`), and verify `just rattle-package` builds and tests the
     unpacked `.crate` archive offline with plain `cargo` and no `snek`.
3. **Accuracy, fuzzing, and `moq-video` evaluation**:
   - Verify every format/matrix/odd-stride edge case against an exact `f64`
     matrix/filter reference (recording max per-channel error and PSNR) and
     add fuzz targets on arbitrary dimensions, strides, and pixel buffers.
   - Evaluate locally against `moq-dev/moq`'s `rs/moq-video` (`src/convert.rs`,
     `src/frame.rs`, `benches/convert.rs`) using an uncommitted
     `[patch.crates-io]` override (never committed), measuring whether
     `kodecs-yuv` cleanly replaces `yuv 0.8` and `fast_image_resize 6`.
   - Report in the draft PR: before/after throughput on x86-64, ARM64 NEON, and
     `wasm32 +simd128` vs `yuv` and `fast_image_resize`, accuracy/max-error
     tables, stripped native and brotli `.wasm` sizes, net `moq-video`
     LOC/dependency delta, and any `mir2rs` SIMD codegen gaps, then pause under
     PR `## Waiting` for a `Maintainer:` keep/revise/drop decision before
     merging or publishing.

## Hosts

- linux - `just ci`, `swole` benchmarks, and Rattle proof checks run on Linux

## Related

- [#653](https://github.com/moq-dev/kodecs/issues/653) - closed `kodecs-media` umbrella issue whose non-lockstep boundary this pure kernel crate respects
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md) - enables container-safe and native ARM64 proving
- [Spike: Add typed decode_access_unit, shared Yuv420, borrowed Parser units, and IDR reporting to kodecs-h264](/quest/m2/kodecs-h264-api-spike.md) - independent codec-level `Yuv420`/NV12 evaluation
