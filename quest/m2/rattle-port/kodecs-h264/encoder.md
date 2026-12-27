# [M] Port the kodecs-h264 encoder to native Rattle

## Goal

Port the Constrained Baseline encoder's syntax writer and encode cores to
proven native Rattle behind a thin `std::thread` row-parallel Rust shell,
preserving 1..N-thread byte identity, clean-room compliance, bit-exact
conformance, and `just compression` parity.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land the encoder after
syntax/transforms and decoder-core so the writer and kernels are graduated once
and the existing row scheduler remains a thin Rust shell.

- Port `kodecs-h264/src/syntax/write.rs` and
  `src/encode/{cavlc,colour,intra,macroblock,macroblock/inter,rate,slice,mod}.rs`
  to `#![total]` / `#![never_panics]` `.rt` modules.
- Keep `encode/rows.rs`'s `std::thread` row-parallel dispatch outside the core.
  Preserve deterministic byte identity for 1..N threads and whatever encoder
  capabilities have already landed on `main` (including any landed speed,
  screen-content, Main/CABAC, or API changes from the unblocked Rust quests).
- Reuse `rattle/h264_transform` from syntax/transforms, retire the upstream
  `rattle/kodecs_h264` and `rattle/h264_transform` shadows only after unique
  parity vectors become permanent tests.
- Prove on Linux, verify 99/99 conformance in debug, release, ASan, and
  `wasm32`, run `just reference`, `just compression` BD-rate and speed on
  x86-64, ARM64 NEON, and `wasm32` `simd128`, run `nix develop --command just
  ci`, and verify offline `cargo package` without `snek`.

## Hosts

- linux - run encoder, compression, conformance, and Rattle proof checks here.

## Required

- [syntax and transforms](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md)
- [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md)

## Related

- [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md)
- [rattle snek pin bump](/quest/m2/rattle-snek-pin-bump.md)
