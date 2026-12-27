# [M] Build a shared native Rattle H.264 DPB for kodecs-h264 and kodecs-vaapi

## Goal

Replace both `kodecs-h264`'s Verus-verified DPB (`kodecs-h264/src/decode/refs.rs`)
and `kodecs-vaapi`'s vendored `cros-codecs` H.264 DPB
(`kodecs-vaapi/src/codec/h264/`) with one proven `#![total]` /
`#![never_panics]` native Rattle `Dpb<H>` exposed from `kodecs-h264` as a
documented, semver-covered public API behind a non-default `dpb` Cargo feature
(`dpb = []`, `decode = ["dpb"]`, with `kodecs-vaapi` enabling
`default-features = false, features = ["dpb"]` while `default-features = false`
remains syntax-only for `kodecs-mpegts`), passing 99/99 bit-exact ITU-T H.264.1
conformance streams in `kodecs-h264` and 98/99 conformance streams plus mock and
hardware tests (`just vaapi`) in `kodecs-vaapi`, deleting
`kodecs-vaapi/src/codec/h264/` and `kodecs-vaapi/src/codec/h264.rs`, and
retiring `kodecs-h264`'s `refs.rs` Verus proofs once Rattle proves them.

Non-goals: creating new workspace crates (`kodecs-bitstream`,
`kodecs-{avc,hevc,av1}-core`), extracting or replacing `kodecs-vaapi`'s H.265
DPB (`kodecs-vaapi/src/codec/h265/`) or H.265/AV1 header writers
(`kodecs-vaapi/src/encode/{bits,h265,av1}.rs`), or porting the rest of
`kodecs-h264` (handled in
[decoder-core.md](/quest/m2/rattle-port/kodecs-h264/decoder-core.md)).

## Plan

Settled (2026-12-26, maintainer, `/quest-import` for
[#652](https://github.com/moq-dev/kodecs/issues/652)):

- ✅ Build one proven native Rattle `Dpb<H>` inside `kodecs-h264` (no new
  published crates), wire both `kodecs-h264` and `kodecs-vaapi` after
  [rattle-workspace-plumbing.md](/quest/m2/rattle-workspace-plumbing.md) and
  vaapi-h264-dpb-rollback-and-conformance.md
  (PR #663), delete `kodecs-vaapi/src/codec/h264/`, and defer
  `kodecs-bitstream`, `kodecs-hevc-core`, and `kodecs-av1-core` until a second
  consumer justifies separate crates.
  - Rejected: folding generic `Dpb<H>` into
    [decoder-core.md](/quest/m2/rattle-port/kodecs-h264/decoder-core.md) (widens an already
    `[L]` port PR to also refactor `kodecs-vaapi` and require `just vaapi` GPU
    validation).
  - Rejected: full 4-crate split (`kodecs-bitstream`,
    `kodecs-{avc,hevc,av1}-core`) (premature crate proliferation and semver
    surface when PR #642 already graduates `rattle/rbsp` and `kodecs-vaapi` is
    the sole H.265/AV1 consumer).
  - Rejected: closing [#652](https://github.com/moq-dev/kodecs/issues/652) and
    keeping two divergent H.264 DPBs in `kodecs-h264` and `kodecs-vaapi`.
- ✅ Expose `Dpb<H>` as a documented, semver-covered public API in `kodecs-h264`
  behind a non-default `dpb` Cargo feature (`dpb = []`, `decode = ["dpb"]`,
  with `kodecs-vaapi` enabling `default-features = false, features = ["dpb"]`),
  keeping `default-features = false` syntax-only for `kodecs-mpegts`
  (`kodecs-mpegts/Cargo.toml:21`).
  - Rejected: `#[doc(hidden)]` non-semver API (a shared DPB should be a clean,
    documented public API rather than hidden behind `#[doc(hidden)]`).
  - Rejected: unconditional public API under `default-features = false`
    (compiles the DPB into syntax-only dependents like `kodecs-mpegts`).

Decided 2026-12-26 (maintainer, `/quest-plan`): remove the stale H.265 graduation and r2-bucket waits. This DPB can run in parallel on shared workspace plumbing and the snek pin, coordinating with the decoder child only for `refs.rs`.

Implementation steps:

1. **Author clean-room native Rattle `Dpb<H>` inside `kodecs-h264`**:
   - Write the generic progressive-frame H.264 DPB cleanly from ITU-T H.264
     (§8.2.4 reference picture list construction and modification, §8.2.5
     reference picture marking and `frame_num` gap handling, Annex C.4 DPB
     bumping and output ordering) and `kodecs-h264/src/decode/refs.rs`
     (1,588 LOC, `MAX_FRAMES = 16`, `MAX_LIST = 32`), strictly following
     `AGENTS.md`'s clean-room rule (ITU-T H.264 spec, papers, OpenH264/edge264
     only — never x264/FFmpeg, and retiring rather than porting the
     BSD-3-Clause `cros-codecs` copy in `kodecs-vaapi/src/codec/h264/`).
   - Write the `.rt` core with `#![total]`, `#![never_panics]`, and zero
     `unsafe` (isolating the generated `mir2rs` runtime and keeping thin Rust
     glue safe, matching the shared Rattle-port rules in
     [rattle-port/README.md](/quest/m2/rattle-port/README.md)). Prove bounded
     capacity (`<= MAX_FRAMES`), bounded loops, valid list indices, and marking
     and output invariants.
   - Parameterize the Rust surface over an opaque backend handle `H`
     (`Arc<Picture>` in `kodecs-h264`, VA surface / decoded frame handle in
     `kodecs-vaapi`) with explicit decode, output, and release actions (plus
     non-destructive validation or rollback support for transactional marking).
   - Expose `Dpb<H>` as a documented, semver-covered public API in `kodecs-h264`
     gated behind a non-default `dpb` Cargo feature (`dpb = []`,
     `decode = ["dpb"]` in `kodecs-h264/Cargo.toml:18-23`), leaving
     `default-features = false` syntax-only for `kodecs-mpegts`
     (`kodecs-mpegts/Cargo.toml:21`) with no new workspace crate and an additive
     `kodecs-h264` API.

2. **Preserve all `kodecs-vaapi` rollback and conformance invariants**:
   - Ensure the shared `Dpb<H>` and `kodecs-vaapi/src/decode.rs` integration
     preserve every invariant locked in by
     vaapi-h264-dpb-rollback-and-conformance.md
     (PR #663) and its mock tests (`kodecs-vaapi/src/decode/test/bounds.rs` and
     `kodecs-vaapi/src/decode/test/bounds/h264.rs`):
     - **Non-IDR rollback vs. failed IDR**: failed SPS rebuilds, failed non-IDR
       sequence changes, and partway-failing MMCO lists leave the active DPB
       and sequence state intact; a failed **IDR** after clearing the DPB is
       **not** rolled back (leaving the DPB empty so subsequent inter slices
       fail loudly rather than silently referencing the prior IDR).
     - **Completed gap frames on inter-slice refusal**: keep completed
       `frame_num` gap frames when the triggering inter slice is refused for
       lacking real references, keeping
       `an_h264_inter_slice_on_an_all_nonexisting_dpb_is_refused`
       (`kodecs-vaapi/src/decode/test/bounds.rs:169`) green unchanged.
     - **`reorder_shortfall`**: preserve dynamic reorder-depth growth across
       repeated SPSs until flush/reset when a stream reorders more frames than
       its SPS declares (`kodecs-vaapi/src/codec/h264/dpb.rs:61,427,441`).
     - **Non-IDR join `max_long_term_frame_idx_plus1` seeding**: seed
       `u32::from(sps.max_num_ref_frames)` when joining/starting at a non-IDR
       picture before any IDR (matching `kodecs-h264/src/decode/decoder.rs`).
     - **§7.4.1.2.4 slice-to-picture boundaries**: reject orphan slices
       (`first_mb_in_slice != 0` with no active picture) and continuation
       slices whose picture-identity fields differ from the active picture.
     - **Gap POC handling**: skip `compute_pic_order_count` for POC type 0
       (`PicOrderCnt::Lsb`) gap frames, pre-validate inferred POCs before
       mutating the DPB, and advance `prev_pic_info` across every inferred
       frame (including wraparound fast-forward prefixes) for POC types 1 and 2.
     - **MMCO 3 and MMCO 6 bounds**: reject
       `long_term_frame_idx >= max_long_term_frame_idx_plus1` per H.264
       §7.4.3.3.

3. **Wire `kodecs-h264` and retire `refs.rs` Verus proofs**:
   - Switch `kodecs-h264/src/decode/decoder.rs` onto the new Rattle `Dpb<H>`
     (instantiated with `Arc<Picture>`), deleting `kodecs-h264/src/decode/refs.rs`
     and retiring its Verus DPB proofs once Rattle proves them.
   - Keep `kodecs-h264`'s remaining Verus proofs (`cavlc.rs` and `picture.rs`)
     intact and passing `just verify` until
     [decoder-core.md](/quest/m2/rattle-port/kodecs-h264/decoder-core.md) retires
     them. The syntax proofs belong to
     [syntax-and-transforms.md](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md),
     and the `decode::mc` kernel contracts belong to the CABAC/MC quest.
   - Update `kodecs-h264/README.md` to document what Rattle proves vs. what
     Verus still checks.

4. **Wire `kodecs-vaapi` and delete `kodecs-vaapi/src/codec/h264/`**:
   - Enable `features = ["dpb"]` on `kodecs-h264` in
     `kodecs-vaapi/Cargo.toml:31` (`default-features = false, features = ["dpb"]`)
     and replace `kodecs-vaapi/src/decode.rs`'s uses of
     `crate::codec::h264::{dpb, picture}` with `kodecs_h264`'s `Dpb<H>` and
     thin VA-API picture-parameter / surface mapping glue.
   - Delete `kodecs-vaapi/src/codec/h264.rs`,
     `kodecs-vaapi/src/codec/h264/dpb.rs` (820 LOC),
     `kodecs-vaapi/src/codec/h264/dpb/model.rs` (457 LOC), and
     `kodecs-vaapi/src/codec/h264/picture.rs` (130 LOC), and remove
     `pub mod h264;` from `kodecs-vaapi/src/codec.rs` (`mod codec` in
     `kodecs-vaapi/src/lib.rs:37` is private, so removing `codec::h264` has no
     public API break). Keep `kodecs-vaapi/src/codec/h265/` and
     `LICENSE.cros-codecs` for the remaining H.265 DPB and VA-API driver code.
   - Adapt or replace the bounded `klaw` history checks if any VA-API driver
     state machine transitions remain outside the Rattle DPB proofs, and update
     `kodecs-vaapi/README.md` (Layout section) to reflect that `kodecs-h264`
     now supplies both H.264 syntax and DPB management.

5. **Verification**:
   - Prove the `.rt` sources via `snek` on x86-64 Linux.
   - Verify 99/99 bit-exact ITU-T H.264.1 conformance in `kodecs-h264`
     (`kodecs-h264/README.md:6`) plus `just reference`.
   - Verify `kodecs-vaapi`: all mock and bounds tests, fuzz seed replay,
     `just miri kodecs-vaapi`, and on an Intel/AMD VA-API host `just vaapi`
     passing 98/99 ITU-T H.264.1 conformance streams (`CVFC1_Sony_C` skipped
     for left/top crop per `kodecs-vaapi/src/decode/conformance.rs:17-21`) plus
     hardware decode/encode tests.
   - Run `nix develop --command just ci` (including remaining Verus proofs),
     verify `kodecs-h264` builds under `--no-default-features` (syntax-only, as
     used by `kodecs-mpegts`) and `--no-default-features --features dpb`, and
     verify offline `cargo package` builds and tests for `kodecs-h264` and
     `kodecs-vaapi` with plain `cargo` and no `snek` on `PATH`.

## Hosts

- linux - `just ci`, Verus, `just vaapi`, and Rattle proof checks run on Linux

## Required

- [Wire shared Rattle workspace plumbing](/quest/m2/rattle-workspace-plumbing.md) - establishes shared snek, MIR, CI, and offline packaging
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md) - unblocks container-safe and ARM64 proving

## Closes

- [#652](https://github.com/moq-dev/kodecs/issues/652)

## Related

- [Port remaining kodecs-h264 syntax, decoder, and encoder to native Rattle](/quest/m2/rattle-port/kodecs-h264/README.md) - coordinates so `refs.rs` is ported to native Rattle once rather than twice
