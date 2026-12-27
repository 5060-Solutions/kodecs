# [M] Port kodecs-mpegts demux and video timing to native Rattle

## Goal

Port `demux/{mod,programs,unclaimed}` and `video` timing to native Rattle behind
thin `std::time::Instant` and `bytes::Bytes` shells. Consume graduated
`kodecs-h265` video timing, preserve #618 structured error variants, and keep
orphan-slice timestamp handling intact.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): keep the demux/video child
behind both the framing foundation and genuine `kodecs-h265` graduation because
its video timing consumes the graduated codec.

- Port `src/video.rs` and `src/demux/{mod,programs,unclaimed}.rs` to
  `#![total]` / `#![never_panics]` `.rt` modules. Consume graduated `kodecs-h265`
  (and `kodecs-h264` through the thin shell where needed) without leaking
  internal codec errors into `kodecs_mpegts::Error`.
- Preserve the additive error variants from
  [PR #618](https://github.com/moq-dev/kodecs/pull/618), discard orphan AVC
  continuation slices after joins or loss, and retain the PES timestamp on the
  first intact picture.
- Verify all demux/video unit, property, damage, and fuzz replay tests,
  `nix develop --command just ci`, relevant `swole` benchmarks, `wasm32`
  compilation for the non-`Instant` core, and offline `cargo package` without
  `snek`.

## Hosts

- linux - run demux, timing, damage/fuzz, and Rattle proof checks here.

## Required

- [framing and clocks](/quest/m2/rattle-port/kodecs-mpegts/framing-and-clocks.md)
- [Graduate kodecs-h265 and rbsp from rattle2 as native Rattle](/quest/m2/kodecs-h265-rattle.md)

## Related

- [#618](https://github.com/moq-dev/kodecs/pull/618) - preserve structured error variants
