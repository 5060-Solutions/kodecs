# [M] Port kodecs-srt ARQ, TSBPD, and connection engine

## Goal

Port demand-driven sender/receiver ARQ buffers, TSBPD clock/drift/RTT/timers,
connection/listener state machines, and the connection engine to proven native
Rattle behind a thin HaiCrypt and RNG shell.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): build on the wire child and the
landed SRT sender redesign from [PR #592](https://github.com/moq-dev/kodecs/pull/592).
Preserve its control-only `Output`, demand-driven `poll_transmit`, NAK
`DropRequest` bound, `StreamId` cap, and GSO unblock.

- Port `protocol/{output,sender/*,receiver/*,time/*}.rs`,
  `connection/{config,dial,engine/*}.rs`, and
  `listener/{mod,session,statistics}.rs` to proven `.rt` modules.
- Prove bounded control-queue growth, no 10 µs timer spin with `budget == 0`,
  bounded ARQ memory, TSBPD drift/RTT behavior, and the #647 fragment-wedge
  fix. Keep `Output` control-only as settled by #592.
- Keep HaiCrypt key derivation/wrapping/CTR, `zeroize`, `chacha20` RNG,
  `Bytes`, `Instant`, tracing, and public API types in thin shell modules. The
  RNG boundary uses `seed: [u8; 32]` from [#664](https://github.com/moq-dev/kodecs/pull/664).
- Verify all `klaw` history models, libsrt interop at 5% bidirectional loss
  with encryption, `srt_connection`/`srt_caller` fuzz replay,
  `swole bench -p kodecs-srt --bench connection`, `nix develop --command just
  ci`, and offline `cargo package` without `snek`.

Do not replace HaiCrypt's RustCrypto primitives or `chacha20` with custom
unproven crypto. Do not implement the paged O(1) receive ring or fused TX
encryption from scratch here (those belong to
[kodecs-srt-zero-copy-ring.md](/quest/m2/kodecs-srt-zero-copy-ring.md)), but if
that unblocked quest lands in Rust ahead of this port, migrate and preserve its
paged ring and fused TX encryption cleanly rather than regressing them.

## Hosts

- linux - run ARQ, TSBPD, engine, interop, models, and Rattle proof checks here.

## Required

- [wire and handshake](/quest/m2/rattle-port/kodecs-srt/wire-and-handshake.md)

## Related

- [SRT zero-copy ring](/quest/m2/kodecs-srt-zero-copy-ring.md)
