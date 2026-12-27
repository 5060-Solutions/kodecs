# [L] Graduate kodecs-h265 and rbsp from rattle2 as native Rattle

## Goal

`kodecs-h265` and `rbsp` are graduated on top of shared Rattle workspace plumbing, and their
crates.io package builds with plain `cargo`, no `snek`, and no network.

Non-goals: folding the extra API redesign from the 2026-12-25 audit comment
(`Option` sub-structs, single-pass `SpsMetadata::parse`, `nuh_layer_id`-aware
`Sps::peek_id`, `Parser::next`) into graduation (explicitly deferred to a
follow-up breaking release after graduation so zero-drift comparison against
`rattle2` holds during the swap); migrating `kodecs-h264`'s bit reader.

## Plan

Prior approval: [kixel-ai/rattle2#281](https://github.com/kixel-ai/rattle2/pull/281)
(merged 2026-12-25) approved `kodecs-h265` graduation, the breaking API, and the
distribution method; R2 bucket provisioning landed in
[kixel-ai/rattle2#289](https://github.com/kixel-ai/rattle2/pull/289).

Decided 2026-12-25 (maintainer, `/quest-import`, building on `kixel-ai/rattle2#281`):

- ✅ Graduate `kodecs-h265` and `rbsp` as native Rattle first and defer the
  2026-12-25 audit comment's extra API redesign to a follow-up breaking release
  after graduation so graduation keeps zero-drift comparison against `rattle2`
  (rejected: folding the extra API redesign into the same breaking release;
  closing until `rattle2` prerequisites ship).

Decided 2026-12-26 (maintainer, `/quest-plan`): split shared snek, CI, MIR,
packaging, and release plumbing into
rattle-workspace-plumbing, then track
the container-safe and ARM64 release in
[rattle-snek-pin-bump](/quest/m2/rattle-snek-pin-bump.md). This quest now
graduates only `rattle/rbsp` and `rattle/kodecs_h265` on top of those shared
quests.

Implementation steps:

1. **Consume the shared workspace plumbing**:
   - Reuse rattle-workspace-plumbing's
     pinned snek, dynamic Rattle discovery, path triggers, unprivileged package
     verification, MIR release isolation, and offline crates.io materialization.
   - Wait for [rattle-snek-pin-bump](/quest/m2/rattle-snek-pin-bump.md) before
     proving on self-hosted public runners. PR #642 can rebase and trim its
     duplicated plumbing after the shared quest lands.
2. **Replace parser and migrate callers**:
   - Replace the handwritten `kodecs-h265` parser and shared bit-reader /
     Annex-B glue (`kodecs-h265/src/bits.rs:6,40`, `kodecs-h265/src/nal.rs:265`)
     with the graduated native Rattle `kodecs-h265` and `rbsp` sources, and drop
     the `kodecs-h264` dependency from `kodecs-h265/Cargo.toml`. `kodecs-h264`
     keeps its own bit reader until H.264 graduates separately.
   - Migrate workspace callers to the graduated breaking API:
     `kodecs-h265/src/pps.rs:160` (`Pps::sps`),
     `kodecs-vaapi/src/decode/h265.rs:49,70,290,319,667`,
     `kodecs-mpegts/src/video/timing.rs:350`,
     `kodecs-h264-reference/src/h265.rs`,
     `kodecs-h264-reference/tests/h265_differential.rs`, and `kodecs-h265/fuzz`.
     If [unify-video-poc-and-au-framing-in-codec-crates.md](/quest/m2/unify-video-poc-and-au-framing-in-codec-crates.md)
     lands in Rust ahead of this graduation, port its additive `kodecs-h265`
     `PocTracker` and `au_boundary` helpers into native Rattle as well and
     rebase `kodecs-mpegts/src/video/timing.rs` and
     `kodecs-vaapi/src/decode/h265.rs` cleanly onto them.
     Update `kodecs-h265/README.md`, `kodecs-h265/MIGRATE.md`,
     and `quest/m2/upstream-sync.md` (retiring `cros-codecs` tracking for
     `kodecs-h265`).
   - Plan the downstream `moq-dev/moq` breaking-bump migration once the graduated
     `kodecs-h265` version publishes to crates.io (verifying against `moq`
     locally with an untracked `[patch.crates-io]` override if needed, never
     committed).
3. **Safety boundary and documented behavior differences**:
   - The translated `rattle2` runtime (`mir2rs/src/rt.rs`) contains `unsafe`
     whereas handwritten `kodecs-h265` currently has none: isolate the generated
     runtime's safety boundary and document its invariants cleanly.
   - Document and preserve the behavior differences noted in `rattle2`'s README
     (including refusal of payloads over 256 MiB) in `kodecs-h265/README.md` and
     `kodecs-h265/MIGRATE.md`.
4. **Verification**:
   - Run zero-drift differential / reference checks (`just reference`, exercising
     `kodecs-h264-reference/tests/h265_differential.rs` against FFmpeg) and
     `nix develop --command just ci`.
   - Verify crates.io tarball packaging (`cargo package` and unpacking the
     generated `.crate` archive) builds and passes tests with plain `cargo`
     offline and without `snek` on `PATH`.
5. **Follow-ups after graduation**:
   - Coordinate `kixel-ai/rattle2`'s `retire-kodecs-h265.md` once this lands.
   - File the deferred follow-up breaking API cleanup issue after graduation
     (`Option` sub-structs, single-pass `SpsMetadata::parse`,
     `nuh_layer_id`-aware `Sps::peek_id`, `Parser::next`).
   - [PCM coding block size bounds](/quest/m2/kodecs-h265-pcm-bounds.md) become
     ready once this lands; keep them out of graduation.

## Hosts

- linux - `just ci`, `just reference`, and Rattle proof checks run on Linux

## Closes

- [#539](https://github.com/moq-dev/kodecs/issues/539)

## Related

- [H.264 streaming slice header](/quest/m2/h264-streaming-slice-header.md) - leaves handwritten `kodecs-h265` untouched ahead of Rattle graduation
- [kodecs-h264 API spike](/quest/m2/kodecs-h264-api-spike.md) - keeps `kodecs-h264`'s bit reader separate from `kodecs-h265` graduation
- [Port pure-Rust codecs and protocols to native Rattle](/quest/m2/rattle-port/README.md) - downstream Rattle ports use the shared workspace plumbing; only H.264 syntax and MPEG-TS video timing consume this quest's graduated codec sources
- [Enforce H.265 §7.4.3.2.1 PCM coding block size bounds in Sps::parse](/quest/m2/kodecs-h265-pcm-bounds.md) - parser fix deferred until graduation lands
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md) - unblocks container-safe proving and native ARM64 proving
