# [M] Port kodecs-srt wire framing and HSv5 handshake

## Goal

Port SRT data/control packet framing, loss-list compression, 31-bit modular
arithmetic, bounded options, and HSv5 handshake/listener SYN-cookie logic to
proven native Rattle.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land the protocol wire and
handshake foundation independently, preserving the 512-byte `StreamId` cap and
bounded loss-list expansion.

- Port `src/packet/{data,control/mod,control/srt,control/loss_compression,modular_num,msg_number,seq_number,socket_id,time}.rs`,
  `src/options/{srt_version,stream_id,units,encryption}.rs`, and
  `src/protocol/handshake/mod.rs`,
  `src/protocol/pending_connection/{mod,connect,hsv5,listen}.rs` to
  `#![total]` / `#![never_panics]` `.rt` modules. These protocol modules own
  HSv5 handshake state. The listener engine keeps its cookie mint/check wiring
  in `listener/mod.rs` with the listener state-machine child.
- Prove wrap-safe 31-bit sequence/message and 32-bit microsecond arithmetic,
  bounded NAK decompression, and the `StreamId` 512-byte cap.
- Keep crypto, RNG, `Bytes`, `Instant`, tracing, and public types outside the
  proven core in thin Rust shell modules. Verify `nix develop --command just
  ci`, `klaw` wire models, fuzz replay, libsrt interop, and offline `cargo
  package` without `snek`.

## Hosts

- linux - run wire, handshake, interop, and Rattle proof checks here.

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)

## Related

- [ARQ, TSBPD, and engine](/quest/m2/rattle-port/kodecs-srt/arq-tsbpd-and-engine.md)
