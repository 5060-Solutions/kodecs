# [M] Port kodecs-mpegts framing, clocks, and T-STD scheduling

## Goal

Port pure-integer 188-byte packet, PSI/SI, PES, descriptor, 33-bit PCR/PTS/DTS
modular clock, release-clock, health, damage, mux-rate, schedule, and step
engines to proven native Rattle. Keep all framing and scheduling independent of
the H.265 video consumer.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): make packet/framing and clock
state independently landable on the shared Rattle plumbing. The slice-1 core
does not need graduated `kodecs-h265`.

- Port `src/{packet,psi,si,descriptor,pes,clock,release_clock,health,damage,mux_rate,schedule,step}.rs`
  to `.rt` with `#![total]` / `#![never_panics]`, zero float and FFI, and
  `targets = ["host", "asan", "wasm32", "armv7"]`.
- Prove termination, no panic/OOB/overflow on arbitrary 188-byte input,
  33-bit wrap arithmetic, bounded PSI/PES assembly, the 200 ms lone-clock
  silence limit and 100 ms restart after PCR, and T-STD scheduling behavior.
  The `step` core consumes a bounded demux-facing cursor/state snapshot from a
  thin shell. `demux-and-video-timing.md` supplies the concrete demuxer later
  without moving or duplicating the scheduler core.
- Keep `std::time::Instant`, `bytes::Bytes`, and public ergonomics in thin
  Rust shell modules under per-module `#[forbid(unsafe_code)]`. Drop
  `rustc-hash` only where the Rattle core replaces it cleanly.
- Verify `nix develop --command just ci`, unit/property/damage/fuzz replay,
  `swole bench -p kodecs-mpegts` read/write, applicable `wasm32` compilation,
  and offline `cargo package` without `snek`.

## Hosts

- linux - run framing, clocks, scheduler, and Rattle proof checks here.

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)

## Related

- [demux and video timing](/quest/m2/rattle-port/kodecs-mpegts/demux-and-video-timing.md)
- [#544](https://github.com/moq-dev/kodecs/issues/544) - closed proposal superseded by the Rattle-first policy
