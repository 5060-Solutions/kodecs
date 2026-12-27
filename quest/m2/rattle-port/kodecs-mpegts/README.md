# Port kodecs-mpegts to native Rattle

## Goal

Port the pure-integer `kodecs-mpegts` transport-stream engine to proven native
Rattle in two independently landable children. The split keeps packet, PSI,
PES, descriptor, clock, release-clock, health, damage, mux-rate, scheduling,
and video timing behavior while preserving the thin `Instant`/`Bytes` Rust
shell and offline crates.io packaging.

Non-goals are replacing `std::time::Instant` in `demux::Arrival` or pulling
MoQ broadcast and ingest concepts into `kodecs-mpegts`.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the former `[L]` port
into framing/clocks and demux/video-timing `[M]` quests. The second child keeps
its genuine dependency on graduated `kodecs-h265` for video timing.

Shared rules are `#![total]` / `#![never_panics]` pure-integer `.rt` cores,
thin shell modules for `Instant`, `Bytes`, `tracing`, and public APIs, isolated
generated runtime, and offline plain `.rs` package verification.

## Hosts

- linux - run `just ci`, damage/fuzz tests, and Rattle proof checks here.

## Related

- [framing and clocks](/quest/m2/rattle-port/kodecs-mpegts/framing-and-clocks.md)
- [demux and video timing](/quest/m2/rattle-port/kodecs-mpegts/demux-and-video-timing.md)
