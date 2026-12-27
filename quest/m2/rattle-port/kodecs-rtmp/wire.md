# [M] Graduate the kodecs-rtmp wire layer

## Goal

Graduate `rattle/kodecs_rtmp_wire` AMF0, chunk, header, serializer, and simple
handshake modules into `kodecs-rtmp`, preserving wire conformance and the
landed #612 timestamp hardening without bringing FP9, HMAC, or `rind` back.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): land the wire layer
independently before sessions, retaining the serializer backward-timestamp
Type 0 fallback and Type 0 to Type 2 interop hardening from
[PR #612](https://github.com/moq-dev/kodecs/pull/612) and
[rattle2#381](https://github.com/kixel-ai/rattle2/issues/381). Per the
2026-12-27 decision unblocking Rust quests, if
[RTMP throughput](/quest/m2/kodecs-rtmp-throughput.md) lands its direct-indexed
`ChunkDeserializer` (`chunk_io/`) in Rust first, preserve and migrate that fast
chunk deserializer into `chunk.rt` rather than regressing to the older
`HashMap`-backed deserializer.

- Graduate `amf0.rt`, `chunk.rt`, `header.rt`, `serializer.rt`, and
  `handshake.rt` with `targets = ["host", "asan", "wasm32", "armv7"]`.
- Drop `sha256.rt` and Flash Player 9 HMAC support. Keep `rml_rtmp` and
  `rml_amf0` MIT notices where derived.
- Migrate unique `rattle2/parity/kodecs` RTMP vectors into permanent tests,
  run `nix develop --command just ci`, `swole bench -p kodecs-rtmp` to catch
  chunk-wire regressions before sessions lands, FFmpeg interop and fuzz replay,
  and verify offline `cargo package` without `snek`.

## Hosts

- linux - run wire, interop, and Rattle proof checks here.

## Related

- [sessions](/quest/m2/rattle-port/kodecs-rtmp/sessions.md)
- [RTMP throughput](/quest/m2/kodecs-rtmp-throughput.md) - if the direct-indexed `ChunkDeserializer` lands in Rust first, migrate and preserve it here
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)
