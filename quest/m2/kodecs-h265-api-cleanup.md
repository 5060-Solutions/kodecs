# [M] Clean up kodecs-h265 parser API for 0.6.0

## Goal

Clean up `kodecs-h265`'s public parser API into a misuse-proof, `kodecs-h264`-aligned
shape and migrate all workspace callers in one breaking `0.6.0` release:

- Replace presence-flag + inferred-value field pairs on `Sps` and `Pps` (and
  optional `Vui` / `Vps` substructures where appropriate) with `Option<T>`
  substructures so absent syntax cannot be misread as present.
- Add one-pass `SpsMetadata::parse` mirroring `kodecs-h264::SpsMetadata::parse`,
  preserving catalog/prefix fields when VUI parsing fails and replacing the
  `Sps::parse` + `Sps::parse_without_vui` double-parse pattern.
- Make `Sps::peek_id` layer-aware by taking `&Nalu<'_>` (fixing enhancement-layer
  `nuh_layer_id > 0 && sps_ext_or_max_sub_layers_minus1 == 7`, where H.265
  F.7.3.2.2.1 omits both `sps_temporal_id_nesting_flag` and
  `profile_tier_level`), and give `Pps::peek_id` the same `&Nalu<'_>` signature
  for symmetry.
- Add typed `Parser::next` / `Parser::parse` unit-enum dispatch and O(1)
  `Arc`-backed parameter-set storage and staging in a thin
  `#[forbid(unsafe_code)]` Rust shell over the proven `.rt` parsers (matching
  `kodecs-h264::Parser`), removing `Parser::duplicate` deep clones.
- Borrow `&self` on `Sps::visible_rectangle` and `Sps::max_dpb_size` instead of
  consuming `self` by value.

Non-goals: waiting for `moq-dev/moq` to adopt `0.5.0` before shipping `0.6.0`,
keeping permanent `_with_x` or flag+value compatibility shims alongside the new
API, changing HEVC wire acceptance semantics (outside fixing layer-aware
`Sps::peek_id`), or adding software / multi-layer HEVC decoding.

## Plan

### Settled decisions

- ✅ **Ship `0.6.0` directly after the regression-test quest rather than waiting
  on `moq-dev/moq` adopting `0.5.0`** (Maintainer): putting
  [kodecs-h265-rbsp-regression-tests.md](/quest/m2/kodecs-h265-rbsp-regression-tests.md)
  in `## Required` ensures all 181 H.265 `stream_cases` inputs and boundary
  tests exist in the repo to run differential `0.5.0`-vs-`0.6.0` parity checks
  during this refactor (step 6), while letting `moq-dev/moq` migrate once
  (`0.4.0 -> 0.6.0`). *Rejected*: holding `0.6.0` until `moq-dev/moq` upgrades
  to `0.5.0` first (forces two breaking migrations downstream for no benefit).
- ✅ **Thin `#[forbid(unsafe_code)]` Rust `Parser` shell with `Arc<Vps>` /
  `Arc<Sps>` / `Arc<Pps>` over proven `.rt` parsers** (Maintainer, consistent
  with [rattle-port/README.md](/quest/m2/rattle-port/README.md) public-API
  ergonomics shells and `kodecs-h264::Parser`): eliminates per-access-unit deep
  clones (`Parser::duplicate` / `copy()`) and `mir2rs` borrowing limits while
  keeping the parameter-set and slice-header parsers themselves proven
  (`#![total]`, `#![never_panics]`) in `.rt`. *Rejected*: keeping `Parser`
  inside `.rt` with owned-copy accessors (forces deep clones on every
  `kodecs-mpegts` access unit and prevents typed `Unit<'a>` dispatch carrying
  shared `Arc` references), or adding parallel Rust helper wrappers over the old
  API (leaves two ways to do every step).

### Implementation steps

1. **Replace flag + inferred-value pairs with `Option<T>` on `Sps`, `Pps` (and
   matching optional `Vui` / `Vps` substructures)**:
   - On `Sps` (`rattle/kodecs_h265/src/sps.rt:486-625`), convert presence-flag +
     value groups into `Option<T>` substructures:
     - `conformance_window_flag` + `conf_win_{left,right,top,bottom}_offset` →
       `conformance_window: Option<ConformanceWindow>` (or `Option<Crop>`).
     - `scaling_list_enabled_flag` + `scaling_list_data_present_flag` +
       `scaling_list` → preserve the three HEVC states (disabled vs
       enabled-with-defaults vs enabled-with-signalled-lists, e.g.
       `scaling_list_enabled: bool` + `scaling_list: Option<ScalingLists>` or an
       explicit enum/struct) so `Pps` still enforces
       `!pps_scaling_list_data_present_flag || sps.scaling_list_enabled` and
       `kodecs-vaapi` still distinguishes flat default from signalled/default
       scaling lists (`kodecs-vaapi/src/decode/h265.rs:907,1007-1009`).
     - `pcm_enabled_flag` + `pcm_*` / `log2_*_pcm_*` → `pcm: Option<Pcm>`.
     - `long_term_ref_pics_present_flag` + `num_long_term_ref_pics_sps`,
       `lt_ref_pic_poc_lsb_sps`, `used_by_curr_pic_lt_sps_flag` →
       `long_term_ref_pics: Option<LongTermRefPics>` (or `Vec` of active entries
       inside `Option`, avoiding callers indexing past the count).
     - `vui_parameters_present_flag` + `vui_parameters` → `vui: Option<Vui>`.
     - `range_extension_flag` + `range_extension` →
       `range_extension: Option<SpsRangeExtension>`.
     - `multilayer_extension_flag` + `inter_view_mv_vert_constraint_flag` →
       `multilayer_extension: Option<SpsMultilayerExtension>`.
     - `scc_extension_flag` + `scc_extension` →
       `scc_extension: Option<SpsSccExtension>`.
     - Drop or derive redundant `num_short_term_ref_pic_sets` where
       `short_term_ref_pic_set.len()` already carries the exact count.
   - On `Pps` (`rattle/kodecs_h265/src/pps.rt:346-438`), convert presence-flag +
     value groups into `Option<T>`:
     - `cu_qp_delta_enabled_flag` + `diff_cu_qp_delta_depth` →
       `diff_cu_qp_delta_depth: Option<u8>`.
     - `tiles_enabled_flag` + tile columns/rows/spacing/widths/heights/loop-filter
       → `tiles: Option<Tiles>` (supplying the inferred single-tile defaults when
       needed by VA-API `VAPictureParameterBufferHEVC`).
     - `deblocking_filter_control_present_flag` + override/disabled/beta/tc →
       `deblocking_filter: Option<DeblockingFilter>`.
     - `scaling_list_data_present_flag` + `scaling_list` →
       `scaling_list: Option<ScalingLists>` (signalled PPS lists only). Do NOT
       tell callers to fall back with `pps.scaling_list.as_ref().or(...)`:
       unlike H.264, HEVC uses non-flat default scaling lists (H.265 7.4.5)
       when `sps.scaling_list_enabled` is true and neither SPS nor PPS signals
       explicit lists (`rattle/kodecs_h265/src/pps.rt:478`). Provide one proven
       helper method, e.g. `Pps::scaling_lists(&self, sps: &Sps) -> Option<ScalingLists>`,
       that returns `None` only when scaling lists are disabled in `sps`,
       returns the PPS's lists when signalled, else the SPS's signalled lists,
       else HEVC's non-flat defaults. Use this helper in `kodecs-vaapi` so
       enabled-but-unsignalled scaling lists are never mistaken for flat
       matrices.
     - `range_extension_flag` + `range_extension` →
       `range_extension: Option<PpsRangeExtension>`.
     - `scc_extension_flag` + `scc_extension` →
       `scc_extension: Option<PpsSccExtension>`.
   - Convert matching optional `Vui` substructures (`timing`, `hrd`,
     `default_display_window`, `video_signal`, `bitstream_restriction`) and
     `Vps` timing (`timing: Option<VpsTiming>`) to `Option<T>` where it removes
     repeated flag checks in `kodecs-mpegts` and `kodecs-h264-reference` and
     aligns with `kodecs-h264::Vui`.

2. **Add one-pass `SpsMetadata::parse` and borrow `&self` on `Sps` helpers**:
   - Add `SpsMetadata` and `SpsMetadata::parse(nalu: &Nalu<'_>) -> Result<SpsMetadata, ParseError>`
     (mirroring `kodecs-h264/src/syntax/sps.rs:679-747`): parse the SPS prefix
     once and carry `vui: Result<Option<Vui>, ParseError>` so callers retain
     catalog/prefix fields (profile/tier/level, ID, coded & cropped dimensions,
     chroma/bit-depth, POC LSB width, sub-layer ordering) even when the VUI or
     tail fails.
   - Remove `Sps::parse_without_vui` (`rattle/kodecs_h265/src/sps.rt:635-640`)
     once `SpsMetadata::parse` replaces it.
   - Change `Sps::visible_rectangle(&self) -> Rect` and
     `Sps::max_dpb_size(&self) -> usize` (`rattle/kodecs_h265/src/sps.rt:777-807`)
     to borrow `&self` instead of taking `self` by value (`mir2rs` already
     exports `&self` methods on `Sps`, as in `kodecs-h264`'s Rattle port; keep
     them in `.rt` if `mir2rs` exports them cleanly, or delegate from the thin
     Rust shell if any borrowing constraint intervenes).

3. **Make `Sps::peek_id` layer-aware and symmetric with `Pps::peek_id`**:
   - Change `Sps::peek_id` (`rattle/kodecs_h265/src/sps.rt:651-659`) to take
     `&Nalu<'_>` (checking `nalu.expect(nal::SPS)?` and unescaping
     `nalu.payload()`). Per H.265 **F.7.3.2.2.1**
     (`MultiLayerExtSpsFlag = nuh_layer_id > 0 && sps_ext_or_max_sub_layers_minus1 == 7`),
     when `nalu.layer() > 0 && max_sub_layers_minus1 == 7`, **both**
     `sps_temporal_id_nesting_flag` (the existing `r.skip(1)`) and
     `profile_tier_level` are omitted and `sps_seq_parameter_set_id` follows
     immediately; only skip the nesting flag and read `ProfileTierLevel` in the
     base/non-inheriting branch. Verify that
     `Sps::peek_id(&Nalu::new(MV_SPS_LAYER1, ...))` returns `Ok(1)` (not
     `Ok(0)`).
   - Update `Pps::peek_id` (`rattle/kodecs_h265/src/pps.rt:441-445`) to take
     `&Nalu<'_>` (checking `nalu.expect(nal::PPS)?` and unescaping
     `nalu.payload()`) for symmetry and to prevent callers passing unstripped
     headers or wrong NAL types.

4. **Move `Parser` staging and typed `Unit<'a>` dispatch into a thin Rust shell**:
   - Keep `Vps::parse`, `Sps::parse`, `SpsMetadata::parse`, `Sps::peek_id`,
     `Pps::peek_id`, `Pps` RBSP/NAL parsing, `SliceHeader` prefix-doubling NAL
     parsing, `Nalu`, `Units`, `PocTracker`, and `au_boundary` proven in `.rt`.
   - Design the `.rt` export boundary for `Pps` and `SliceHeader` parsing so the
     `specs.SpsWithin` / `specs.PpsWithin` preconditions are preserved cleanly
     (either via proven `.rt` entry points that validate/re-check or opaque
     proven wrappers), and keep `stream_cases` in `rattle/kodecs_h265/src/cases.rt`
     exercising the full 181-stream interpreter-vs-translation check.
   - Implement `Parser` in a `#[forbid(unsafe_code)]` Rust module
     (`rattle/kodecs_h265/src/parser.rs`, re-exported from `src/lib.rs`) storing
     `Arc<Vps>`, `Arc<Sps>`, and `Arc<Pps>` (plus stored raw PPS RBSP + `stale`
     flag so an incompatible SPS replacement still keeps the stale PPS until a
     reread succeeds, preserving [#769](https://github.com/moq-dev/kodecs/pull/769)):
     - Implement `Clone` on `Parser` (O(1) `Arc::clone` of stored parameter-set
       entries, removing `Parser::duplicate` and `.rt` deep `copy()`).
     - Add typed `Unit<'a>` enum (`Vps`, `Sps`, `Pps`, `Slice`, `EndOfSequence`,
       `EndOfBitstream`, `Other` / `Unsupported` carrying `Arc` parameter sets
       alongside `SliceHeader` and `Nalu<'a>`, mirroring
       `kodecs-h264/src/syntax/parser.rs:158-261`) with `Parser::next`,
       `Parser::parse`, and `Parser::parse_unit`, plus `vps`/`sps`/`pps`
       accessors returning `Option<&Arc<T>>` (or `Option<Arc<T>>`) and
       `max_nal_bytes(&self) -> usize`.
     - Drop the now-unused `.rt` `Parser` exports from
       `rattle/kodecs_h265/snek.toml` and `rattle/kodecs_h265/src/parser.rt`
       (keeping only what `cases.rt` needs if `cases.rt` uses an internal helper).

5. **Migrate all workspace callers, tests, docs, and MIR proofs**:
   - `kodecs-vaapi/src/decode/h265.rs`: replace raw `nalu.kind()` dispatch
     (`256-320`) and `sps.clone().max_dpb_size()` (`833`) with `Parser` typed
     `Unit` dispatch, `Arc<Sps>` / `Arc<Pps>` directly from `Unit::Slice`, and
     `Option<T>` field access.
   - `kodecs-mpegts/src/video/timing.rs`: replace `Parser::duplicate`
     (`175-179`), raw NAL kind matching (`192-215`), and `hevc_picture`
     (`287-311`) with O(1) `Parser::clone`, typed `Unit` dispatch, and
     `Option<Vui>` / `Option<Timing>` access (matching the AVC path at lines
     `113-155`).
   - `demo/wasm/src/lib.rs`: update `Parser::hevc` (`95-145`) to use typed
     `Unit` dispatch and `Option<T>` fields.
   - `kodecs-h264-reference/src/h265.rs` and `tests/h265_differential.rs`:
     update to typed `Unit` dispatch, `&self` `visible_rectangle()`, and
     `Option<T>` fields; confirm zero FFmpeg differential regressions.
   - `rattle/kodecs_h265`: update `Cargo.toml` version to `0.6.0` (or note
     release-plz breaking commit `feat(kodecs-h265)!:` per workspace convention),
     update `src/tests.rs`, `src/fuzz.rs`, `src/cases.rt`, `proofs/`, `specs/`,
     and add a `## kodecs-h265 0.5 -> 0.6` section to
     `rattle/kodecs_h265/MIGRATE.md`.
   - Add targeted unit tests for: `Option<T>` present/absent cases on `Sps` and
     `Pps`; one-pass `SpsMetadata::parse` preserving prefix fields on bad VUI
     (including `SPS_ZERO_COLOUR` and truncated VUI); layer-1
     `Sps::peek_id(&nalu)` with `max_sub_layers_minus1 == 7` (e.g.
     `MV_SPS_LAYER1`) and `Pps::peek_id(&nalu)`; `Parser::clone` O(1) staging
     sharing `Arc::ptr_eq` across clones; and stale-PPS reparse parity.

6. **Verify**:
   - **Differential parity against `0.5.0` (must run before trusting regenerated
     `mir/cases.txt` hashes)**: because changing `Sps`/`Pps`/`Vps` layouts,
     replacing `Sps::parse_without_vui`, and moving `Parser` to Rust invalidates
     existing `stream_cases` hashes (`just rattle-prove` regenerates hashes from
     the refactored `.rt` code alone and cannot catch a field-mapping bug or a
     Rust `Parser` eviction/stale-PPS regression by itself), temporarily depend
     on published `kodecs-h265 = "0.5.0"` in a throwaway comparison test (removed
     before landing) that replays all 181 `mir/cases.txt` stream inputs plus the
     handwritten boundary tests and fixtures through both `0.5.0` and the new
     Rust `Parser` / `Sps` / `Pps` / `Vps` API, asserting identical mapped
     fields, `visible_rectangle`, `max_dpb_size`, `scaling_lists`, POC outputs,
     parameter-set eviction, stale-PPS reparse, and error variants (aside from
     the intentional layer-1 `Sps::peek_id` fix).
   - Keep `rattle/kodecs_h265/src/tests.rs` exercising the shipped Rust `Parser`
     shell across all 181 `mir/cases.txt` stream inputs (in addition to
     `translation_matches_the_interpreter` covering the proven `.rt` parsers).
   - Run `just rattle-prove` on Linux and commit the updated
     `rattle/kodecs_h265/mir/` records alongside the sources.
   - Run `nix develop --command just ci` (including `rattle-check`,
     `rattle-package`, `wasm32-unknown-unknown` check, `clippy`, `test`, and
     `doctest`), plus `kodecs-h264-reference` `h265_differential` tests.

## Hosts

- linux - `just rattle-prove` and `just ci` run on Linux

## Required

- [kodecs-h265-rbsp-regression-tests.md](/quest/m2/kodecs-h265-rbsp-regression-tests.md) - run the breaking API refactor against the full 181-stream H.265 regression suite

## Closes

- [#745](https://github.com/moq-dev/kodecs/issues/745)
