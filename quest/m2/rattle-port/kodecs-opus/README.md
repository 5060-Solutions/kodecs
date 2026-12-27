# Port kodecs-opus to native Rattle

## Goal

Graduate `rattle/opus_range` and `rattle/comb`, then port `kodecs-opus` framing,
SILK, CELT, multistream, and encoder/decoder cores into proven native Rattle
behind a thin Rust API shell. Preserve bit-exact libopus 1.6.1 and RFC 8251
parity across native and `wasm32`, zero external runtime dependencies,
`BSD-3-Clause` libopus notices, and offline crates.io `.rs` builds.

Non-goals are DRED, OSCE, LACE, and NoLACE neural features and changes to the
public API or `Error::InvalidPacket` semantics.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the former `[L]` port
into framing/range/comb, SILK, and CELT/API `[M]` quests. The framing child
lands first, SILK follows it, and top-level API integration follows both because
`safe::decoder` and `safe::encoder` own both a CELT and a SILK core.

Shared rules are `#![total]` / `#![never_panics]` Rattle cores, thin shell
modules with per-module `#[forbid(unsafe_code)]`, isolated generated
`mir2rs`, and plain `.rs` crates.io materialization. Preserve every
`BSD-3-Clause` libopus notice and document Rattle-proven versus tested behavior
in `kodecs-opus/README.md`.

## Hosts

- linux - run `just ci`, the Opus harness, and Rattle proof checks here.

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md)
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)

## Related

- [framing, range, and comb](/quest/m2/rattle-port/kodecs-opus/framing-range-and-comb.md)
- [SILK](/quest/m2/rattle-port/kodecs-opus/silk.md)
- [CELT and API](/quest/m2/rattle-port/kodecs-opus/celt-and-api.md)
- [rattle2 float-DSP spike](https://github.com/kixel-ai/rattle2/issues/352)
