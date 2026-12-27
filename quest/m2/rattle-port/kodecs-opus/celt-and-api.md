# [M] Port Opus CELT and top-level API cores to native Rattle

## Goal

Port `kodecs-opus/src/safe/celt/*` and the top-level `decoder`, `encoder`, and
`math` cores into proven native Rattle, then retire the `rattle/opus_range` and
`rattle/comb` shadows upstream after all callers use the graduated modules.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): make this the integration child
because `safe::decoder` and `safe::encoder` each own both CELT and SILK state.
It therefore requires framing/range/comb and SILK.

- Port CELT MDCT, FFT, bands, CWRS, energy, LPC, pitch, rate, VQ, prefilter,
  decoder, and encoder modules plus `safe/{decoder,encoder/*,multistream}.rs`
  and the top-level `safe/math.rs` integration to
  `#![total]` / `#![never_panics]` `.rt` modules. Keep `internals` benchmark
  hooks and public API wrappers in thin Rust shell modules with per-module
  `#[forbid(unsafe_code)]`.
- Preserve RFC 6716 LBRR, including `InbandFec`, `set_inband_fec`,
  `set_packet_loss_perc`, `packet::has_lbrr`, `decode_fec` and `decode_fec_float`,
  and keep their differential tests against libopus.
- Update `kodecs-opus/README.md` to state the Rattle MIR-proven versus tested
  boundary while preserving the crate's no-`unsafe` claim accurately around
  the isolated generated runtime and keeping the `BSD-3-Clause` attribution.
- Verify bit-exact libopus 1.6.1 and RFC 8251 parity, native x86-64 and ARM64
  NEON plus `wasm32` `simd128` benchmarks via `swole`, `nix develop --command
  just ci`, and offline `cargo package` without `snek`. Migrate unique parity
  vectors and file retirement of `rattle/opus_range` and `rattle/comb`.

## Hosts

- linux - run CELT, top-level API, harness, benchmark, and Rattle proof checks.

## Required

- [framing, range, and comb](/quest/m2/rattle-port/kodecs-opus/framing-range-and-comb.md)
- [SILK](/quest/m2/rattle-port/kodecs-opus/silk.md)
