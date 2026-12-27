# [M] Graduate Opus framing, range coding, and comb kernels

## Goal

Graduate `rattle/opus_range` and `rattle/comb`, and port Opus packet/config
framing, range encoding, and multistream framing into proven native Rattle.
Isolate the generated `mir2rs` runtime while keeping public Rust wrappers and
offline crates.io packaging intact.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land the framing and range
foundation independently before SILK and CELT integration.

- Graduate `rattle/opus_range` in place of
  `kodecs-opus/src/safe/range/decoder.rs` and `rattle/comb` in place of
  `safe/celt/comb.rs`.
- Port `safe/range/encoder.rs`, `packet.rs`, and `config.rs` plus the
  multistream framing, mapping, and validation boundary to `.rt` modules with
  `#![total]` / `#![never_panics]` and
  `targets = ["host", "asan", "wasm32", "armv7", "simd"]` where vectorized.
  Keep the `safe/multistream.rs` Decoder/Stream implementation that owns CELT
  and SILK state in `celt-and-api.md`, where its dependencies are available.
  Avoid 64-bit-only `core::*_faithful` intrinsics so `wasm32` remains clean,
  and isolate the generated `mir2rs` runtime from the handwritten shell.
- Verify packet and range differential vectors, `nix develop --command just
  ci`, Opus harness coverage, and offline `cargo package` without `snek`.
  File the upstream shadow-retirement follow-up once the full Opus port has
  migrated unique `parity/kodecs` vectors.

## Hosts

- linux - run framing, range, harness, and Rattle proof checks here.

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)

## Related

- [SILK](/quest/m2/rattle-port/kodecs-opus/silk.md)
- [CELT and API](/quest/m2/rattle-port/kodecs-opus/celt-and-api.md)
