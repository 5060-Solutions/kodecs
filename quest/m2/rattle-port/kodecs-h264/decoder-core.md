# [M] Port the remaining kodecs-h264 decoder to native Rattle

## Goal

Port the remaining `kodecs-h264` decoder modules to proven native Rattle after
syntax/transforms and CABAC/motion compensation land. This covers CAVLC, intra
prediction, deblocking, picture and reference management, SEI, slices,
macroblocks, state, and decoder coordination, including `refs.rs` with the
shared native Rattle DPB.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): keep decoder state in a child
that can land after CABAC/MC and syntax/transforms, coordinating `refs.rs` with
`h264-shared-rattle-dpb.md` so the DPB is ported once.

- Port `kodecs-h264/src/decode/{cavlc,intra,deblock,deblock/strength,refs,picture,sei,slice,slice/cabac,slice/inter,macroblock,state,tables,unescape,decoder}.rs`
  into `#![total]` / `#![never_panics]` `.rt` modules. Keep the clean-room rule
  from `AGENTS.md` and fail unsupported profiles instead of guessing.
- Build on the graduated CABAC and motion-compensation kernels. Reuse the shared
  `Dpb<H>` and skip a second `refs.rs` port. Preserve the
  DPB, slice-to-picture, reference-list, and output invariants while retiring
  only the Verus proofs covered by Rattle.
- Update `kodecs-h264/README.md` and decoder trust-boundary docs to distinguish
  Rattle MIR proofs, generated `mir2rs` runtime checks, thin-shell checks, and
  conformance, fuzz, sanitizer, and reference tests. Any cleanup of shared
  `AGENTS.md`, `justfile`, or `flake.nix` Verus machinery requires maintainer
  agreement after this child proves it is the last consumer.
- Prove all `.rt` modules on Linux, run 99/99 conformance in debug, release,
  ASan, and `wasm32`, `just reference`, `nix develop --command just ci`, and
  offline `cargo package` without `snek`. Migrate unique parity vectors and
  retire the remaining decoder-side Verus surface after proof coverage lands.

## Hosts

- linux - run decoder, conformance, reference, sanitizer, and Rattle proof
  checks here.

## Required

- [Port kodecs-h264 CABAC and motion compensation to native Rattle](/quest/m2/kodecs-h264-cabac-mc-rattle.md)
- [syntax and transforms](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md)
- [shared H.264 DPB](/quest/m2/h264-shared-rattle-dpb.md)

## Related

- [shared H.264 DPB](/quest/m2/h264-shared-rattle-dpb.md)
- [encoder](/quest/m2/rattle-port/kodecs-h264/encoder.md)
- [rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [rattle snek pin bump](/quest/m2/rattle-snek-pin-bump.md)
