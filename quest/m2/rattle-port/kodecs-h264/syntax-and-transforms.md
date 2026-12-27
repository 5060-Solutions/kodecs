# [M] Graduate kodecs-h264 syntax and transform kernels

## Goal

Graduate `rattle/kodecs_h264` syntax parsing over `rbsp` and
`rattle/h264_transform` SATD, forward/inverse transform, and quantization
kernels into `kodecs-h264`. Retire the syntax Verus proofs and handwritten
transform SIMD once the Rattle contracts cover them.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land syntax and transform
kernels as the first independently usable H.264 port child. It requires the
graduated `rbsp` from `kodecs-h265-rattle.md` and consumes shared workspace
plumbing rather than duplicating PR #642's CI setup.

- Graduate `rattle/kodecs_h264` on top of `rbsp`, including the streaming EBSP
  reader when [rattle2#290](https://github.com/kixel-ai/rattle2/issues/290)
  lands. Replace `kodecs-h264/src/syntax/{bits,nal,parser,pps,scaling,slice,sps}.rs`
  while preserving `Config::max_level` byte-0 NAL budgeting.
- Graduate `rattle/h264_transform` (`satd4x4`, `forward4x4`, `quant4x4`,
  `satd16x4`, `satd16x16`, and inverse kernels) in place of
  `kodecs-h264/src/decode/transform/simd.rs` and `src/encode/kernels.rs`.
- Retire only the covered syntax-parser Verus proofs and transform SIMD. Keep
  CAVLC and macroblock decoder proofs working by preserving the `BitReader::wf()`
  contract as a compatibility spec on the graduated reader (an isolated
  `external_body` shell is acceptable). Remove that compatibility shim only
  when `decoder-core.md` graduates the dependent proofs.
- Prove `.rt` modules with `targets = ["host", "asan", "wasm32", "armv7", "simd"]`
  where vectorized, run syntax and transform differential tests, 99/99
  conformance, `just reference`, `just compression`, `nix develop --command
  just ci`, and offline `cargo package` without `snek`.
- Migrate unique `rattle2/parity/kodecs` syntax and transform vectors into
  permanent tests and file retirement of `rattle/kodecs_h264` and
  `rattle/h264_transform` after the full port retires their shadow copies.

## Hosts

- linux - run syntax, transform, conformance, and Rattle proof checks here.

## Required

- [Graduate kodecs-h265 and rbsp from rattle2 as native Rattle](/quest/m2/kodecs-h265-rattle.md)

## Related

- [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md)
- [encoder](/quest/m2/rattle-port/kodecs-h264/encoder.md)
- [rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [rattle snek pin bump](/quest/m2/rattle-snek-pin-bump.md)
