# [M] Port the Opus SILK core to native Rattle

## Goal

Port `kodecs-opus/src/safe/silk/*` decoder and encoder fixed-point DSP cores
to proven native Rattle after framing, range coding, and comb kernels land.
Preserve bit-exact parity against libopus 1.6.1 and RFC 8251 vectors.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): keep SILK's fixed-point DSP in
its own independently verifiable child before top-level CELT/SILK API wiring.

- Port SILK LSF/LPC, pitch, CNG, resampler, analysis/control, decoder, encoder,
  and the shared `safe/math.rs` fixed-point helpers to `.rt` with `#![total]` / `#![never_panics]` and the shared
  target set. Keep public types and generated-runtime boundaries in thin Rust
  modules with per-module `#[forbid(unsafe_code)]`.
- Check numerical parity against libopus 1.6.1 and RFC 8251, run the Opus
  harness, `nix develop --command just ci`, and offline `cargo package` without
  `snek`. Preserve `BSD-3-Clause` notices.

## Hosts

- linux - run SILK harness and Rattle proof checks here.

## Required

- [framing, range, and comb](/quest/m2/rattle-port/kodecs-opus/framing-range-and-comb.md)

## Related

- [CELT and API](/quest/m2/rattle-port/kodecs-opus/celt-and-api.md)
