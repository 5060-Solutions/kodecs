# [M] Unify H.264/H.265 POC derivation and access-unit boundary framing in kodecs-h264 and kodecs-h265

## Goal

Eliminate duplicated H.264/H.265 Picture Order Count (POC) state machines and
Annex-B access-unit / primary-picture boundary checks across `kodecs-mpegts`,
`kodecs-vaapi`, `kodecs-h264`, and `kodecs-h264-harness` by exposing shared
POC and boundary helpers directly in `kodecs-h264` (`default-features = false`)
and `kodecs-h265` (in Rust today, or native Rattle once each crate graduates) —
reusing dependencies callers already carry with zero new workspace crates and
zero breaking API changes.

Non-goals: creating a new `kodecs-bitstream` or `kodecs-hevc-core` crate
(explicitly deferred on [#652](https://github.com/moq-dev/kodecs/issues/652) /
[PR #668](https://github.com/moq-dev/kodecs/pull/668)), unifying full H.264 DPB
management (already planned in
[PR #668](https://github.com/moq-dev/kodecs/pull/668)), changing
`kodecs-vaapi/src/fuzz.rs`'s garbage-tolerant test-only splitter, or adding a
software H.265 decoder.

## Plan

Decided 2026-12-26 (maintainer-delegated, structural simplification audit,
following the clean-public-API / no-new-crates precedent settled on
[#652](https://github.com/moq-dev/kodecs/issues/652) /
[PR #668](https://github.com/moq-dev/kodecs/pull/668)):

- ✅ Export clean, documented, additive public `PocTracker`, `PictureId`
  (H.264 7.4.1.2.4), and header-byte `au_boundary` helpers directly from
  `kodecs-h264` (`default-features = false`) and `kodecs-h265` (the original
  "wait for native Rattle graduation" timing was superseded by the 2026-12-27
  decision below), aligning with `kodecs-h264`'s documented remuxing/timestamping
  scope and serving downstream `moq-mux` with zero new crates.
  - Rejected: `#[doc(hidden)]` shims (already rejected by maintainer on
    [#652](https://github.com/moq-dev/kodecs/issues/652) for shared codec
    helpers, and leaves downstream remuxers unable to use them).
  - Rejected: folding into
    [kodecs-h264-api-spike.md](/quest/m2/kodecs-h264-api-spike.md)'s breaking
    release (these helpers are purely additive under `default-features = false`,
    and the API spike explicitly excludes `kodecs-h265`).
  - Rejected: keeping separate copies across `kodecs-mpegts`, `kodecs-vaapi`,
    and `kodecs-h264-harness` (active bug-breeding duplication).

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit):

- ✅ Unblock from [kodecs-h265-rattle.md](/quest/m2/kodecs-h265-rattle.md) and
  [rattle-port/kodecs-h264/syntax-and-transforms.md](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md)
  so duplicated POC/boundary state machines can be unified now in Rust (or
  directly in native Rattle for whichever crate has already graduated) and
  migrated cleanly when the remaining Rattle port lands. If this quest lands
  before [PR #642](https://github.com/moq-dev/kodecs/pull/642) graduates
  `kodecs-h265`, [kodecs-h265-rattle.md](/quest/m2/kodecs-h265-rattle.md)
  carries the follow-on step to port the additive `kodecs-h265`
  `PocTracker`/`au_boundary` helpers into native Rattle and rebase
  `kodecs-mpegts/src/video/timing.rs` and `kodecs-vaapi/src/decode/h265.rs`.

Verified cross-crate duplication on syntax crates that callers already depend on:

- **Duplicated H.264 POC derivation (ITU-T 8.2.1)**:
  - `kodecs-mpegts/src/video/timing.rs` (`AvcPoc` + adapter structs `AvcSlice`,
    `AvcHeader`, `AvcSps`), `kodecs-vaapi/src/decode.rs` (`pic_order_count`,
    types 0/1/2 + MMCO 5 — not deleted by
    [PR #668](https://github.com/moq-dev/kodecs/pull/668)), and `kodecs-h264`'s
    decoder (`poc`) independently implement ITU-T 8.2.1 POC derivation
    (`kodecs-h264/src/lib.rs` already documents that its syntax parsers support
    PAFF/MBAFF fields specifically for timestamp derivation and remuxing).
- **Duplicated H.265 POC derivation (ITU-T 8.3.1)**:
  - `kodecs-mpegts/src/video/timing.rs` (`HevcPoc` + `prevTid0Pic` tracking)
    and `kodecs-vaapi` (`kodecs-vaapi/src/codec/h265/picture.rs`
    `PictureData::new_from_slice` for 8.3.1 MSB/LSB wrap +
    `kodecs-vaapi/src/decode/h265.rs` `prev_tid0_pic` tracking and
    `finish_picture` commit) independently implement the same H.265 8.3.1
    wrap and `PrevTid0Pic` filter over `kodecs-h265`'s `SliceHeader` and `Sps`.
- **Two distinct boundary-check families (must stay distinct helpers)**:
  - *Header-byte AU boundary classification (2–3 leading NAL bytes, no SPS/PPS)*:
    `kodecs-mpegts/src/video.rs` (`Codec::boundary`, `Codec::end`) classifies
    arriving NALs mid-PES on their first 2–3 bytes before parameter sets arrive
    (H.264 7.4.1.2.3 including data partitions B/C, H.265 7.4.2.4.4 /
    F.7.4.2.4.4 base-layer check).
  - *Parsed H.264 7.4.1.2.4 primary-picture identity comparison*:
    `kodecs-h264/src/decode/decoder.rs` (`same_picture`),
    `kodecs-h264-harness/src/split.rs` (`First` / `First::differs`), and
    `kodecs-vaapi/src/decode.rs` (rejecting a second picture inside one AU,
    hardened in [PR #663](https://github.com/moq-dev/kodecs/pull/663)) each
    compare parsed `(NaluHeader, SliceHeader, Sps)` primary-picture identity
    fields.

Implementation (in Rust today — or directly in native Rattle for whichever
crate has already graduated; `rattle-port` migrates any Rust helpers when
porting):

1. **Expose two-phase (`derive` + `commit`) `PocTracker`s in `kodecs-h264` (syntax-only) and `kodecs-h265`**:
   - Add `PocTracker` in `kodecs-h264` under `default-features = false`
     (handling frames and PAFF/MBAFF fields, POC types 0/1/2, `frame_num` wrap,
     MMCO 5 reset, and overflow refusal; proven in `.rt` if ported, or keeping
     Verus green in Rust) and a matching `PocTracker` in `kodecs-h265` (ITU-T
     8.3.1 `PrevTid0Pic` + checked MSB/LSB wrap + IRAP/CRA/BLA reset).
   - **Two-phase commit contract**: `derive(&self, ...) -> Result<PocOutput, Error>`
     is strictly non-mutating and returns the derived count(s) (both
     `top_field_order_cnt` and `bottom_field_order_cnt` for H.264, which
     `kodecs-vaapi` needs) alongside a state-update token; `commit(&mut self, update)`
     applies the previous-picture state advance. `kodecs-mpegts` calls `derive`
     then `commit` immediately; `kodecs-h264` and `kodecs-vaapi` call `derive`
     first and `commit` only after the picture is stored (preserving
     `kodecs-vaapi/src/decode/h265.rs`'s `Rollback::Restore` invariant without
     snapshotting `prev_tid0_pic` on failed slices).
   - Delete `AvcPoc`, `AvcSlice`, `AvcHeader`, `AvcSps`, and `HevcPoc` in
     `kodecs-mpegts/src/video/timing.rs`, delete `pic_order_count` in
     `kodecs-vaapi/src/decode.rs`, replace `kodecs-h264`'s internal POC logic,
     and replace `kodecs-vaapi/src/codec/h265/picture.rs` (`PictureData::new_from_slice`
     MSB/LSB wrap) + `kodecs-vaapi/src/decode/h265.rs` (`prev_tid0_pic`) with
     `kodecs_h265::PocTracker`.
2. **Expose two separate boundary helpers matching the two caller contracts**:
   - **Header-byte AU boundary classifier (no parameter sets required)**:
     expose `kodecs_h264::au_boundary(nal: &[u8])` (2-byte check covering VCL
     `first_mb_in_slice == 0`, non-VCL AU starters, and data partitions B/C)
     and `kodecs_h265::au_boundary(nal: &[u8])` (3-byte check covering
     `first_slice_segment_in_pic_flag`, base-layer `nuh_layer_id == 0`,
     nonzero `nuh_temporal_id_plus1`, and leading non-VCL types). Migrate
     `kodecs-mpegts/src/video.rs` (`Codec::boundary` / `Codec::end`) onto
     these helpers so `Assembly::next` still closes an AU on the first 2–3
     bytes of the next NAL and handles TS joins before SPS/PPS arrive.
   - **Parsed H.264 7.4.1.2.4 primary-picture identity (`PictureId`)**:
     expose `kodecs_h264::PictureId::new(nal: NaluHeader, header: &SliceHeader, sps: &Sps)`
     and `PictureId::same_picture(&self, other: &Self) -> bool` comparing every
     7.4.1.2.4 field (`frame_num`, `pps_id`, `field_pic`/`bottom_field`,
     `nal_ref_idc != 0`, `pic_order_cnt_type` + type-0/type-1 POC fields, IDR
     type, and `idr_pic_id`). Migrate `kodecs-h264/src/decode/decoder.rs`
     (replacing `same_picture`'s field checks while keeping its `Arc::ptr_eq`
     SPS, `marking`, and `first_mb_in_slice` checks),
     `kodecs-h264-harness/src/split.rs` (replacing `First` / `First::differs`
     while keeping its `started` check for back-to-back identical IDRs), and
     `kodecs-vaapi/src/decode.rs` (combining `PictureId::same_picture` with its
     existing `first_mb_in_slice == 0` check so back-to-back IDRs with
     identical 7.4.1.2.4 fields are still refused as a second picture). Leave
     `kodecs-vaapi/src/fuzz.rs` (`units` / `classify`) untouched as a
     garbage-tolerant test-only splitter.
3. **Ordering independence with `kodecs-mpegts` Rattle port**:
   - This quest does not block
     [rattle-port/kodecs-mpegts/framing-and-clocks.md](/quest/m2/rattle-port/kodecs-mpegts/demux-and-video-timing.md):
     if `rattle-port/kodecs-mpegts/demux-and-video-timing.md` lands first, this quest replaces the
     Rattle/shell `AvcPoc`, `HevcPoc`, and `Codec::boundary` logic directly
     with calls into the graduated `kodecs-h264` and `kodecs-h265` `.rt`
     helpers; if this quest lands first, `rattle-port/kodecs-mpegts/demux-and-video-timing.md`
     inherits them automatically.
4. **Verification**:
   - Verify `nix develop --command just ci` (including Verus `just verify`, and
     `snek` proofs for any `.rt` modules), `kodecs-mpegts` video
     timing/damage/fuzz tests, `kodecs-vaapi` H.264/H.265 mock + DPB rollback
     tests + `just vaapi`, `kodecs-h264-harness` split/conformance tests, and
     offline `cargo package`.

## Hosts

- linux - runs `just ci`, Verus, and `just vaapi`

## Related

- [Graduate kodecs-h265 and rbsp from rattle2 as native Rattle](/quest/m2/kodecs-h265-rattle.md) - if `#642` lands first, add `kodecs-h265`'s `PocTracker`/`au_boundary` in `.rt`; otherwise `#642` ports them and rebases `kodecs-mpegts`/`kodecs-vaapi` callers
- [Port kodecs-h264 syntax and transforms to native Rattle](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md) - migrates `kodecs-h264`'s `PocTracker`/`PictureId`/`au_boundary` into Rattle if this lands in Rust first
- [Port kodecs-mpegts demux, mux, clocks, and T-STD scheduler to native Rattle](/quest/m2/rattle-port/kodecs-mpegts/demux-and-video-timing.md) - orthogonal ordering; whichever lands second consumes the shared `kodecs-h264`/`kodecs-h265` helpers directly
- [Spike: Add typed decode_access_unit, shared Yuv420, borrowed Parser units, and IDR reporting to kodecs-h264](/quest/m2/kodecs-h264-api-spike.md) - complementary `kodecs-h264` access-unit API work
- [PR #668](https://github.com/moq-dev/kodecs/pull/668) - shared native Rattle H.264 `Dpb<H>` driving `kodecs-h264` and `kodecs-vaapi`
- [PR #663](https://github.com/moq-dev/kodecs/pull/663) - H.264 VA-API multi-slice boundary and gap-POC hardening in `kodecs-vaapi/src/decode.rs`
- [Bump the shared snek pin after the container-safe release](/quest/m2/rattle-snek-pin-bump.md)
