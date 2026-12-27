# Port kodecs-rtmp to native Rattle

## Goal

Graduate `rattle/kodecs_rtmp_wire` and port `kodecs-rtmp` messages,
Enhanced RTMP capabilities, client/server sessions, and sans-IO `Io` to proven
native Rattle behind a thin Rust shell. Preserve wire conformance, `klaw`
models, FFmpeg interop, the `rml_rtmp`/`rml_amf0` MIT notices, and offline
crates.io `.rs` builds.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the former `[L]` port
into independently landable wire and sessions `[M]` quests. Wire lands first
with the #612 timestamp hardening, then sessions enforces the landed bounds and
#658 status/error taxonomy.

Shared rules are `#![total]` / `#![never_panics]` Rattle cores, thin shell
modules for `bytes::Bytes`, RNG, and public API, isolated generated runtime,
and plain `.rs` crates.io materialization.

## Hosts

- linux - run `just ci`, interop, `klaw`, and Rattle proof checks here.

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)

## Related

- [wire](/quest/m2/rattle-port/kodecs-rtmp/wire.md)
- [sessions](/quest/m2/rattle-port/kodecs-rtmp/sessions.md)
- [RTMP throughput](/quest/m2/kodecs-rtmp-throughput.md)
