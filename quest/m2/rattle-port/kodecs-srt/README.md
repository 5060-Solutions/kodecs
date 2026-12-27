# Port kodecs-srt to native Rattle

## Goal

Port the pure sans-IO `kodecs-srt` protocol core to proven native Rattle in
wire/handshake and ARQ/TSBPD/engine children. Preserve libsrt interop, `klaw`
models, Apache-2.0 `srt-rs` notices, and offline crates.io `.rs` builds while
keeping HaiCrypt and RNG in the thin Rust shell.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the former `[L]` port
into wire/handshake and ARQ/TSBPD/engine `[M]` quests. The second child follows
the landed sender redesign and carries its control-only `Output`, demand-driven
`poll_transmit`, #647 fragment-wedge fix, and #664 RNG seed boundary.

Non-goals are replacing `kodecs-srt`'s HaiCrypt RustCrypto primitives
(`aes`, `aes-kw`, `ctr`, `hmac`, `pbkdf2`, `sha1`, `zeroize`) or `chacha20` RNG,
and implementing the paged O(1) receive ring and fused TX encryption from
[kodecs-srt-zero-copy-ring.md](/quest/m2/kodecs-srt-zero-copy-ring.md) from
scratch (however, per the 2026-12-27 decision unblocking Rust quests, if that
quest lands in Rust ahead of this port, migrate and preserve its paged ring and
fused TX encryption cleanly rather than regressing them).

Shared rules are `#![total]` / `#![never_panics]` Rattle cores, thin shell
modules for HaiCrypt, `chacha20`, `Bytes`, `Instant`, tracing, and public APIs,
isolated generated runtime, and offline plain `.rs` package verification.

## Hosts

- linux - run `just ci`, libsrt interop, `klaw`, fuzz replay, and Rattle proof
  checks here.

## Related

- [wire and handshake](/quest/m2/rattle-port/kodecs-srt/wire-and-handshake.md)
- [ARQ, TSBPD, and engine](/quest/m2/rattle-port/kodecs-srt/arq-tsbpd-and-engine.md)
- [SRT zero-copy ring](/quest/m2/kodecs-srt-zero-copy-ring.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)
