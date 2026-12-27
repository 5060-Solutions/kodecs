# Port kodecs-h264 to native Rattle

## Goal

Graduate `rattle/kodecs_h264` syntax over graduated `rbsp`,
`rattle/h264_transform` kernels, the remaining `kodecs-h264` decoder, and its
Constrained Baseline encoder into proven native Rattle. The three independently
landable children keep 99/99 bit-exact ITU-T H.264.1 conformance, 1..N-thread
encoder determinism, clean-room compliance, and offline crates.io `.rs`
packaging intact.

Non-goals are implementing half-pel encoder caching, complexity ME reuse, and a
64-bit `BitWriter` ([encoder speed](/quest/m2/kodecs-h264-encoder-speed.md)),
screen-content compression ([screen content](/quest/m2/kodecs-h264-screen-content.md)),
opt-in Main/CABAC encoding ([Main/CABAC encode](/quest/m2/kodecs-h264-main-cabac-encode.md)),
or breaking public API redesign ([API spike](/quest/m2/kodecs-h264-api-spike.md))
from scratch if they have not yet landed — however, if any of those unblocked
Rust quests land on `main` before the corresponding child ports, migrate and
preserve them cleanly in the Rattle port rather than regressing them.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the former `[L]`
`kodecs-h264` port into syntax/transforms, decoder core, and encoder `[M]`
quests. All children use the shared workspace plumbing and snek pin. Syntax
keeps its genuine `rbsp` dependency, decoder core follows CABAC/MC and the
shared DPB, and the encoder follows syntax/transforms after the decoder core
provides the motion-search, picture, state, and macroblock types it calls.

Shared rules for every child:

- Work strictly from the ITU-T H.264 specification, papers, and permissively
  licensed OpenH264 or edge264 material. Never read x264, FFmpeg, or other
  copyleft codec source while writing this code.
- Write pure cores as `.rt` modules with `#![total]`, `#![never_panics]`, and
  zero `unsafe`. Keep `cfg`, threading, and public API glue in thin Rust shell
  modules. Retire Verus only when the corresponding Rattle proof covers the
  invariant, and document the remaining tested-only boundary.
- Preserve the existing `kodecs-h264` Verus surface until each child retires
  its proofs. The decoder output remains bit-for-bit with the reference and
  unsupported streams fail loudly.
- Materialize plain `.rs` sources in the crates.io archive and verify the
  unpacked package offline with no `snek` on `PATH`.

## Hosts

- linux - run `just ci`, conformance, reference, compression, and Rattle proof
  checks here.

## Related

- [syntax and transforms](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md)
- [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md)
- [encoder](/quest/m2/rattle-port/kodecs-h264/encoder.md)
- [CABAC and motion compensation](/quest/m2/kodecs-h264-cabac-mc-rattle.md)
- [shared H.264 DPB](/quest/m2/h264-shared-rattle-dpb.md)
