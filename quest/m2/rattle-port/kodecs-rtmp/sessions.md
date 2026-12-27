# [M] Port kodecs-rtmp sessions and sans-IO Io to native Rattle

## Goal

Port `kodecs-rtmp` messages, Enhanced RTMP capabilities, client/server session
state machines, and sans-IO `Io` into proven native Rattle after the wire layer
lands. Enforce the landed resource bounds and fixed status/error descriptions,
including #658's additive error taxonomy.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land session state machines on
top of the wire child. Per the 2026-12-27 decision unblocking Rust quests, if
[RTMP throughput](/quest/m2/kodecs-rtmp-throughput.md) lands its vectored `Io`
TX shell (`io.rs`) in Rust first, preserve and migrate that vectored TX shell
here rather than regressing it (the `ChunkDeserializer` half lives in
[wire.md](/quest/m2/rattle-port/kodecs-rtmp/wire.md)); otherwise leave that
optimization to the throughput quest.

- Port `src/{messages/*,capabilities.rs,connection.rs,client/*,server/*,drive/*,io.rs}`
  to `#![total]` / `#![never_panics]` `.rt` modules enforcing
  `MAX_STREAMS = 256`, `MAX_ASSEMBLY`, `MAX_INPUT`, pending-reply bounds, and
  `connect` description bounds.
- Preserve #658 fixed status descriptions and additive `Error::Limit` variants.
  Keep `bytes::Bytes`, RNG injection, and public traits in thin Rust shell
  modules under per-module `#[forbid(unsafe_code)]`, retaining MIT notices.
  Retire `rml_rtmp`/`rml_amf0` upstream-sync code tracking once the port lands,
  while retaining the MIT notices for derived code.
- Verify `klaw` history/session models, FFmpeg interop, fuzz replay,
  `swole bench -p kodecs-rtmp` with no regression before throughput work,
  `nix develop --command just ci`, and offline `cargo package` without `snek`.
  Retire `rattle/kodecs_rtmp_wire` and its RTMP parity shadow after migration.

## Hosts

- linux - run sessions, models, interop, and Rattle proof checks here.

## Required

- [wire](/quest/m2/rattle-port/kodecs-rtmp/wire.md)

## Related

- [RTMP throughput](/quest/m2/kodecs-rtmp-throughput.md)
- [Extract sans-IO kodecs-flv](/quest/m2/kodecs-flv.md)
