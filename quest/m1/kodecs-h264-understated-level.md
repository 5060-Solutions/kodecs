# [M] Decode H.264 streams whose SPS understates level_idc

## Goal

Decode H.264 streams whose SPS understates `level_idc` (such as a 1920x1088
stream signalling Level 3.1) by promoting DPB and NAL framing limits by default
to the smallest fitting ITU-T Table A-1 level (up to `Level::L6_2`), while:

- preserving the wire `sps.level` field untouched for writers, encoders, and
  diagnostics;
- keeping decoded pixel output bit-exact;
- enforcing `Config::max_level` (in `kodecs-h264::Decoder`) and `Bounds::level`
  (in `kodecs-vaapi`) against the **effective** level so an understated SPS
  (e.g. `level_idc = 31` on a 4K/8K frame) can never bypass caller resource
  bounds; and
- continuing to fail with `Error::Level` on any stream exceeding `Level::L6_2`
  (`MAX_FS`, `MAX_DPB_MBS`, side-length limit 1055 MBs, or 16 reference/DPB
  frames) or violating non-level constraints.

Non-goals: gating level promotion behind an opt-in `Config` flag, rewriting wire
`sps.level`, relaxing non-level decoder scope rules (interlaced, non-4:2:0,
non-8-bit, transform bypass, invalid `level_idc` outside Table A-1 in
`check_decoder_scope`, or `max_dec_frame_buffering < max_num_ref_frames`), or
changing `kodecs-h265` level admission.

## Plan

### Settled decisions

- ✅ **Default-on bounded promotion in `Sps` and `Decoder` up to `Level::L6_2`**
  (Maintainer): fixes the software playback regression in `moq-video` after
  `moq-dev/moq#14783` removed OpenH264 (which decoded understated-level streams
  with a warning), matches real-world encoder behavior, and keeps pixel output
  bit-exact while still rejecting anything past `Level::L6_2` or outside decoder
  scope with `Error::Level` / `Error::Unsupported`. *Rejected*: keeping strict
  parse and forcing every caller to rewrite `level_idc` (breaks interoperability
  with real encoders), or hiding promotion behind an opt-in `Config` knob
  (leaves the default path broken for `moq-video`).
- ✅ **Preserve wire `sps.level` and enforce `Config::max_level` / VA-API
  `Bounds::check` against the effective level** (Maintainer): prevents a hostile
  peer from bypassing `max_level` with an understated `level_idc`, while keeping
  wire `sps.level` exact for `syntax::write`, `encode`, and diagnostics.
  *Rejected*: mutating `sps.level` in place (corrupts wire reporting and round-trip
  serialization), or checking `Config::max_level` against wire `sps.level` (DoS
  bypass via understated `level_idc` on 4K/8K frames).

### Coordination with PR #766 (Rattle H.264 syntax port)

Open PR [#766](https://github.com/moq-dev/kodecs/pull/766) ports H.264 syntax
parsing from Verus/Rust (`kodecs-h264/src/syntax/sps.rs`) to native Rattle
(`kodecs-h264/src/level.rt` and `kodecs-h264/src/sps.rt`, specifically
`Sps::read` around lines 354–418 and `Sps::check_decoder_scope` around lines
437–460). When claiming this quest, inspect `main`:

- If `#766` has already landed, implement effective-level promotion in
  `kodecs-h264/src/level.rt` and `kodecs-h264/src/sps.rt`, update the Rattle
  specs/proofs (`kodecs-h264/specs/`, `kodecs-h264/proofs/`), and regenerate MIR
  records with `just rattle-prove`.
- If `#766` has not yet landed, implement it in `kodecs-h264/src/syntax/sps.rs`
  while keeping the Verus proofs (`Sps::wf` and `Sps::lemma_dpb_bounded` at
  `sps.rs:802-846`) verified.

### Implementation steps

1. **Compute effective level and promoted `Limits` in `Sps`**:
   - Define a deterministic Table A-1 level ordering (`L1 < L1B < L1_1 < ... < L6_2`,
     respecting `constraint_set3_flag` for 1b in Baseline/Main/Extended) and a
     helper that finds the smallest Table A-1 level `>= stated_level` (up to
     `Level::L6_2`) whose `Limits::new(profile, constraint_set3, candidate)`
     satisfies all A.3.1 / E.2.1 level constraints simultaneously:
     - `fs <= limits.max_fs` (where `fs = width_mbs * height_mbs`);
     - side lengths: `width_mbs * width_mbs <= 8 * limits.max_fs` and
       `height_mbs * height_mbs <= 8 * limits.max_fs`;
     - DPB frames: `required_dpb <= (limits.max_dpb_mbs / fs).min(16)`, where
       `required_dpb = max(1, max_num_ref_frames, max_dec_frame_buffering)`
       (keeping `max_num_ref_frames > 16` and
       `max_dec_frame_buffering < max_num_ref_frames` as `Error::Level`, while
       `Vui::parse` at `kodecs-h264/src/syntax/sps.rs:623` already rejects
       `max_dec_frame_buffering > 16` with `Error::Range` before level
       admission).
   - In `Sps::from_rbsp` (`kodecs-h264/src/syntax/sps.rs:866-945`, or
     `Sps::read` in `sps.rt`):
     - Keep `sps.level` as the wire `level_idc` read from the bitstream.
     - Read VUI before finalizing `limits` and `max_dpb_frames` so promotion
       accounts for `fs`, side lengths, `max_num_ref_frames`, and VUI
       `max_dec_frame_buffering` in one consistent step.
     - If wire `level` is unknown to Table A-1 for `profile`, preserve the
       existing `Level::L6_2` fallback for `Sps::from_rbsp` (checking that the
       picture and DPB fit `L6_2`, else returning `Error::Level`) while keeping
       `Sps::check_decoder_scope` returning `Error::Range` for an unknown
       `level_idc` (such as `level_idc = 9` outside High profiles).
     - Populate `sps.limits` and `sps.max_dpb_frames` from the effective level's
       `Limits`.
     - If no Table A-1 level up to `Level::L6_2` fits, return `Error::Level`.
   - Keep `SpsBuilder::build` (`kodecs-h264/src/syntax/write.rs:760`) strict:
     because `SpsBuilder::build` round-trips through `Sps::from_rbsp`, add an
     explicit check comparing the built SPS's `effective_level()?` against the
     requested `self.sps.level` (in Table A-1 order) and returning
     `Error::Level` when the requested level is too small, so callers writing
     new SPSs cannot silently emit non-conforming bitstreams.
   - Expose `pub fn effective_level(&self) -> Result<Level, Error>` on `Sps`
     (non-breaking API addition that works safely on hand-built `Sps` values
     without breaking existing struct literals):
     - Return `Err(Error::Range)` when `width_mbs == 0 || height_mbs == 0`
       (never dividing by zero on a hand-built zero-sized `Sps`).
     - Return `Err(Error::Level)` when `max_num_ref_frames > 16`, when VUI
       restriction is present with `max_dec_frame_buffering > 16` or
       `max_dec_frame_buffering < max_num_ref_frames`, or when no Table A-1
       level up to `Level::L6_2` fits `(width_mbs, height_mbs, required_dpb)`.
     - For an unknown wire `level_idc` that fits `Level::L6_2`, return
       `Ok(Level::L6_2)` (matching `Sps::from_rbsp` and existing `level_order`).
     - Otherwise return `Ok(effective)` where `effective` is the smallest Table
       A-1 level `>= self.level` that fits all constraints above (if a stored
       field is chosen instead of a method, document the breaking `Sps` API
       change clearly in the PR).
   - Update `Sps::check_decoder_scope` (`kodecs-h264/src/syntax/sps.rs:961-995`,
     or `sps.rt:437-460`) to validate `Limits::new(self.profile, constraint_set3, self.level)?`
     for known-level existence (`Error::Range`), then validate side lengths,
     `max_num_ref_frames`, and `max_dec_frame_buffering` against the **effective**
     level's `Limits` and `max_dpb_frames` (still rejecting anything above
     `Level::L6_2` with `Error::Level`).

2. **Preserve Verus / Rattle invariants and verify framing + DPB paths**:
   - Confirm `Sps::wf` and `Sps::lemma_dpb_bounded` (`sps.rs:802-846`, or the
     equivalent `specs.SpsWithin` / `specs.LimitsWithin` in `.rt` / `.antt`)
     still hold unconditionally: promoted `Limits` come from `Limits::new` up to
     `L6_2`, so `max_fs <= MAX_FS`, `max_dpb_mbs <= MAX_DPB_MBS`,
     `1 <= max_dpb_frames <= 16`, and
     `max_dpb_frames * fs <= limits.max_dpb_mbs <= MAX_DPB_MBS`.
   - Audit `Parser::framing_budget` (`kodecs-h264/src/syntax/parser.rs:316-333`),
     `Parser::parse_unit` (`247`), `Parser::parse_pps` (`284`),
     `Decoder::slice_limit` (`kodecs-h264/src/decode/decoder.rs:844`), and
     `dpb::Limits::new` (`kodecs-h264/src/dpb.rs:82-112`):
     - Because `sps.limits` and `sps.max_dpb_frames` reflect the effective level,
       `Parser::framing_budget` (still clamped by `self.initial_max_bytes`,
       which `Decoder` seeds from `Config::max_level`) and `dpb::Limits::new`
       automatically use the promoted bounds without allowing a stream to exceed
       `Config::max_level`.
     - Verify `dpb::Limits::new` when given a hand-built or promoted `Sps`
       retains its `<= MAX_FRAMES` (16) guard.

3. **Enforce `Config::max_level` and decode limits against effective level**:
   - In `kodecs-h264/src/decode/decoder.rs`:
     - Update `check_level` / `level_order` (`1383-1416`) to compare
       `sps.effective_level()?` (with `L1B` ordered between `L1` and `L1_1`)
       against `config.max_level`, returning `Error::MaxLevel` whenever the
       effective level exceeds `max_level` (and propagating `Error::Level` /
       `Error::Range` if `effective_level()` fails).
     - Update `slice::mv_range(building.sps.effective_level().unwrap_or(building.sps.level))`
       at `decoder.rs:1108` so streams promoted into `L6..=L6_2` are not falsely
       rejected by the `< L6` motion-vector clamp.
   - In `kodecs-vaapi/src/decode.rs`:
     - Update `self.bounds.check(format.coded, ...)` at `decode.rs:795-803` to
       check against `sps.effective_level()?` (fixing `Bounds::check` at
       `119-132` if needed so `L1B` (`9`) vs `L1` (`10`) ordering is consistent,
       while ensuring an understated 4K/8K SPS with `level_idc = 31` is checked
       as `51`/`60` and rejected when `Bounds::level` is lower).
     - Keep `MinLumaBiPredSize8x8` (`decode.rs:2093`) verified against H.264
       bitstream semantics (wire `sps.level` reflects what the encoder assumed
       for sub-8x8 bi-pred constraints; verify whether wire or effective level
       matches hardware/software parity and document the rationale).
   - Update public doc comments describing the stated level so callers know
     effective-level promotion applies:
     - `kodecs-vaapi/src/decode.rs:73-75` (`Config::max_level` — document that
       for H.264 it bounds the effective level after understated-level
       promotion, not only wire `level_idc`).
     - `kodecs-h264/src/syntax/sps.rs:757`, `:861`, `:955-959` (`Sps::limits`,
       `Sps::from_rbsp`, and `Sps::check_decoder_scope`, or their equivalents in
       `sps.rt`).

4. **Tests and validation**:
   - Update existing tests whose assertions depended on rejecting promotable
     understated levels:
     - `kodecs-h264/tests/scope.rs:164-174` and `:199-204`
       (`overlevel_512x16_4f.h264`, a real x264 512x16 16-ref fixture labelled
       Level 1): this stream now promotes to Level 1.1 (`max_dpb_frames == 16`,
       `check_decoder_scope() == Ok(())`) and should decode cleanly; update the
       scope assertion and add a decode check on this fixture.
     - `kodecs-h264/tests/recovery/access_unit.rs:470-486` (1920x1080 labelled
       Level 3): this stream now promotes to Level 4.0 and decodes; keep an
       unparseable `Error::Level` recovery case using a stream exceeding
       `Level::L6_2` and verify the understated 1920x1080 Level 3 stream
       decodes.
   - Add unit, decoder, and VA-API mock tests covering:
     1. A 1920x1088 SPS claiming `level_idc = 31` parses with `sps.level == Level::L3_1`,
        `sps.effective_level() == Ok(Level::L4)`, Level 4.0 `limits` and
        `max_dpb_frames == 4`, and decodes bit-for-bit identically to the same
        stream with `level_idc = 40`.
     2. Promotion triggered individually by `max_num_ref_frames`, VUI
        `max_dec_frame_buffering`, and side-length (`width_mbs^2 > 8 * MaxFS` /
        `height_mbs^2 > 8 * MaxFS`).
     3. `SpsBuilder::build` still returns `Error::Level` when the requested
        level is too small (e.g. `Level::L3` with 1920x1080), and
        `Sps::effective_level()` returns `Err(Error::Range)` on a hand-built
        zero-sized `Sps` and `Err(Error::Level)` on a hand-built `> L6_2` `Sps`.
     4. Understated 4K/8K SPS (e.g. `level_idc = 31` on a 3840x2160 or 7680x4320
        frame) is rejected by `Config::max_level` (`Error::MaxLevel`) in
        `kodecs-h264::Decoder` and by `Bounds::level` (`DecodeErrorKind::Limit`)
        in `kodecs-vaapi`.
     5. A stream exceeding `Level::L6_2` (`fs > MAX_FS`, side > 1055 MBs,
        `max_num_ref_frames > 16`, or `required_dpb * fs > MAX_DPB_MBS`) still
        fails with `Error::Level`, `max_dec_frame_buffering > 16` still fails
        with `Error::Range`, and an unknown `level_idc` still fails
        `check_decoder_scope` with `Error::Range`.
   - Run `nix develop --command just ci` on Linux (including Verus proofs or
     `just rattle-prove` + `rattle-check` depending on `#766` status, `clippy`,
     `test`, and `kodecs-vaapi` tests).

## Hosts

- linux - Verus proofs / `just rattle-prove` and `just ci` run on Linux

## Closes

- [#775](https://github.com/moq-dev/kodecs/issues/775)

## Related

- [#766](https://github.com/moq-dev/kodecs/pull/766) - ports `kodecs-h264` SPS parsing from Verus/Rust to native Rattle (`sps.rt` / `level.rt`)
