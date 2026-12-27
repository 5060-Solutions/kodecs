# [M] Fix VA-API wedged-surface destroy, silent decoder poisoning, DPB edge cases, and #677 FFI guardrails

## Goal

Fix the deterministic `vaDestroySurfaces`-on-wedged-context FFI violation,
silent decoder poisoning paths, pre-validation GPU submission, and H.264/H.265
DPB conformance edge cases shipped in `kodecs-vaapi 0.8.1`
([#673](https://github.com/moq-dev/kodecs/pull/673),
[#663](https://github.com/moq-dev/kodecs/pull/663),
[#662](https://github.com/moq-dev/kodecs/pull/662)), and tighten the two
internal FFI guardrails from unreleased
[#677](https://github.com/moq-dev/kodecs/pull/677) (`095dd626`, queued in
release PR [#683](https://github.com/moq-dev/kodecs/pull/683)) before
`kodecs-vaapi 0.8.2` publishes.

Non-goals: reverting `#677`'s `-1,581` LoC wrapper collapse, replacing
`kodecs-vaapi`'s H.264 DPB with the shared native Rattle DPB
([h264-shared-rattle-dpb.md](/quest/m2/h264-shared-rattle-dpb.md)), or
provisioning the VA-API CI runner ([nightly-vaapi.md](/quest/m1/nightly-vaapi.md)).

## Plan

Implementation steps:

1. **Fix P0 active-target `vaDestroySurfaces` on wedged-context poisoning**:
   - In `kodecs-vaapi/src/encode.rs:785-809` (`Encoder::submit_source`), when
     `self.rebuild_context()` (`:801`) fails after poisoning the wedged context
     (`self.dead` with context forgotten), call `Self::retain_source(source)`
     before returning `Err` so `Source::Direct(surface)` is never passed to
     `vaDestroySurfaces` while bound as the leaked wedged context's active
     `vaBeginPicture` render target.
   - Fix the matching latent hazard in `H264::finish_picture`
     (`kodecs-vaapi/src/decode.rs:1150-1164`) and `h265::Decoder::finish_picture`
     (`kodecs-vaapi/src/decode/h265.rs:649-667`): if `rebuild_context()` poisons
     on an earlier handle's ambiguous sync, retire and retain/forget the failed
     picture's local `handle` so `PooledSurface::drop` (`pool.rs:146-152`)
     cannot call `vaDestroySurfaces` if the free list is full.
   - Add mock tests hitting both encoder (`Source::Direct` + `queue_depth >= 2`
     + `Mid` error + earlier slot ambiguous sync) and decoder paths.

2. **Fix silent decoder poisoning and error classification**:
   - In `kodecs-vaapi/src/decode.rs` (`:628-735, 1183, 1233, 1832`) and
     `kodecs-vaapi/src/decode/h265.rs` (`:584, 689`):
     - Whenever `Target::drop` (e.g., `dpb.clear()` on IDR with
       `no_output_of_prior_pics_flag = 1`) or `retire()` encounters an ambiguous
       sync failure, immediately call `self.poison()` and surface the underlying
       driver error rather than returning `Ok(())` with un-retired surfaces.
     - Check `self.is_poisoned()` in `H264::begin_picture`,
       `h265::Decoder::begin_picture`, and `Decoder::flush()`, and add a `Drop`
       impl on `Decoder` ensuring a poisoned session always retains its live
       VA handles even if dropped without another method call.
     - Classify poisoned-session and rebuild errors as `DecodeErrorKind::Driver`
       rather than `DecodeErrorKind::Surface` (`decode.rs:629, 651, 679, 695`).

3. **Validate H.264 MMCO before GPU submission and fix H.264/H.265 DPB edge cases**:
   - In `kodecs-vaapi/src/decode.rs:1155-1182`, validate `reference_pic_marking`
     (and DPB capacity) *before* invoking GPU `run(picture, ...)` so malformed
     MMCOs fail cleanly without submitting work to libva or stalling in
     `Target::drop`.
   - In `Slice::same_picture` (`kodecs-vaapi/src/decode.rs:1526`), compare PPS
     contents (`self.pps == other.pps`, since `Pps` derives `PartialEq` at
     `kodecs-h264/src/syntax/pps.rs:12`) instead of `pps_id` (and not
     `Arc::ptr_eq`, because `parse_pps` allocates a new `Arc` on every parse,
     which would reject harmless byte-identical PPS repeats that `kodecs-h264`
     accepts). This rejects mid-picture PPS replacements that change QP,
     weights, or entropy coding per ITU-T H.264 §7.4.1.2.3/7.4.2.2 while
     staying compatible with encoders that repeat identical PPSs.
   - In `kodecs-vaapi/src/decode.rs:870-878`, avoid triggering a false
     `frame_num` gap after joining on a non-reference non-IDR I-frame when no
     reference picture has been decoded yet.
   - In `kodecs-vaapi/src/decode.rs:831-837`, call `abandon_idr` if an IDR's
     SPS parses but fails `h264_format`, `check_scope`, or `bounds.check`,
     matching parser-error IDR abandonment at `:958`.
   - In `kodecs-vaapi/src/decode/h265.rs:405-430`, check
     `pic.nalu_type.is_rasl() && self.irap_no_rasl_output_flag` *before*
     `self.apply_sps(&sps)?` drains/rebuilds the sequence, and reset
     `self.prev_tid0_pic` / set `self.irap_no_rasl_output_flag = true` on a
     failed mid-stream IRAP `Rollback::Drain` (`h265.rs:236, 455-458`).

4. **Tighten unreleased `#677` internal FFI guardrails and docs before `v0.8.2`**:
   - Replace untyped safe `Buffer::from_param<T>` (`kodecs-vaapi/src/buffer.rs:48-59`,
     `context.rs:99`, `picture.rs:110`) with a small sealed `unsafe trait VaParam`
     binding each VA parameter struct to its exact `VABufferType::Type` (or
     require `unsafe`), restoring compile-time `(kind, T)` soundness.
   - Add a compile-time `const { assert!(std::mem::offset_of!(Self, value) == std::mem::size_of::<bindings::VAEncMiscParameterBuffer>()) }`
     in `MiscEncParamBuffer<T>` (`buffer.rs:94-109`). (Do not add
     `..Default::default()` to explicit VA struct literals in `encode/av1.rs`
     or `vpp.rs`: struct update syntax does not zero C padding bytes and fails
     `clippy::needless_update`, and libva never reads C struct padding.)
   - Remove the duplicate sync-poisoning paragraph in
     `kodecs-vaapi/MIGRATE.md:46-75`.

5. **Verification**:
   - Add mock unit tests for every bug above, run `nix develop --command just ci`,
     `just miri kodecs-vaapi`, and `just vaapi` on real Intel/AMD hardware
     (explicitly noting any hardware gap if unavailable).
   - Attribute culprits with `quest pr caused-by`:
     [#673](https://github.com/moq-dev/kodecs/pull/673),
     [#663](https://github.com/moq-dev/kodecs/pull/663),
     [#662](https://github.com/moq-dev/kodecs/pull/662) (severity `high`), and
     [#677](https://github.com/moq-dev/kodecs/pull/677) (unreleased, severity
     `medium`).

## Hosts

- linux - run `just miri kodecs-vaapi` and real-GPU `just vaapi` verification.

## Related

- [Build a shared native Rattle H.264 DPB for kodecs-h264 and kodecs-vaapi](/quest/m2/h264-shared-rattle-dpb.md) - will later supersede `kodecs-vaapi`'s H.264 DPB while preserving these invariants
- [Unify H.264/H.265 POC derivation and access-unit boundary framing in kodecs-h264 and kodecs-h265](/quest/m2/unify-video-poc-and-au-framing-in-codec-crates.md) - touches `Slice::same_picture` in `m2`
- [Run the VA-API tests every night](/quest/m1/nightly-vaapi.md) - adds automated GPU CI once the VA-API runner lands
