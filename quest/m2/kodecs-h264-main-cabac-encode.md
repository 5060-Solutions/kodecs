# [M] Add opt-in Main profile (CABAC) encoding to kodecs-h264

## Goal

Add opt-in Main profile (`profile_idc = 77`, `entropy_coding_mode_flag = 1`)
CABAC entropy encoding to `kodecs-h264::Encoder` via an additive, non-breaking
`encode::Config` setting (defaulting to Constrained Baseline so existing
callers and bitstreams remain unchanged), closing the CAVLC-vs-CABAC BD-rate
gap across `camera`, `screen`, and `slides` while preserving 1..N-thread byte
identity, bit-exact reconstruction parity with `kodecs-h264::Decoder` and
FFmpeg, and strict clean-room compliance (`AGENTS.md`).

Non-goals: changing the default encoder profile away from Constrained Baseline,
adding B-frames, adding High-profile 8×8 transforms or scaling matrices, or
breaking existing `encode::Config` constructors.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit):

- ✅ Add opt-in Main profile (CABAC) encoding as a standalone `[M]` quest
  alongside Constrained Baseline screen-content improvements
  ([kodecs-h264-screen-content.md](/quest/m2/kodecs-h264-screen-content.md)),
  unblocked to land in Rust now (or directly in Rattle if
  [encoder.md](/quest/m2/rattle-port/kodecs-h264/encoder.md) lands first) and
  migrated cleanly into Rattle when the encoder ports.

Work (in Rust today, or directly in native Rattle if `encoder.md` lands first;
strictly clean-room from ITU-T H.264 §9.3, papers, and permissive
OpenH264/edge264 only — never x264 or FFmpeg source):

1. **Additive public `encode::Profile` configuration**:
   - Add a `#[non_exhaustive]` `encode::Profile` enum
     (`ConstrainedBaseline` default, `Main`) and a field/builder setter on
     `encode::Config` (keeping `Config::new` returning Constrained Baseline for
     full semver compatibility).
   - Emit Main profile SPS (`profile_idc = 77`, `constraint_set1_flag = 1`,
     `constraint_set0_flag = 0`) and PPS (`entropy_coding_mode_flag = 1`), plus
     `cabac_init_idc` in the slice header, when `Profile::Main` is selected.
2. **Clean-room CABAC arithmetic encoder and macroblock binarization (ITU-T H.264 §9.3)**:
   - Implement the §9.3.4 arithmetic encoding engine (`codILow`, `codIRange`,
     `bitsOutstanding`, `EncodeDecision`, `EncodeBypass`, `EncodeTerminate`,
     and RBSP trailing-bit byte alignment) and §9.3.2–9.3.3 context-model
     binarization for I and P macroblocks (skip flags, `mb_type`, intra modes,
     MVD, CBP, `mb_qp_delta`, coded block flags, significance maps,
     `coeff_abs_level_minus1`, and `I_PCM` fallback), reusing `kodecs-h264`'s
     existing context-initialization tables (`decode::tables`) so encoder and
     decoder share one table source.
   - Keep CABAC state slice-local (or row-independent if multi-row encoding
     uses slice-per-row / serial entropy coding after parallel analysis —
     preserve exact 1..N-thread byte identity, matching how CAVLC codes rows
     in parallel analysis and deterministic output order).
3. **CABAC-aware RD cost estimation**:
   - Ensure mode/MV/CBP bit-cost estimation reflects CABAC coding (e.g.
     context-state or static-entropy bit estimates) so Main profile realizes
     real BD-rate savings over Constrained Baseline across `camera`, `screen`,
     and `slides` without blowing up encode latency.
4. **Verification**:
   - Add round-trip unit and fuzz tests verifying every encoded Main-profile
     stream (including `I_PCM` overflow macroblocks, rate changes via
     `set_rate`, and multi-thread `1/2/4/8` byte identity) decodes bit-exact
     in `kodecs-h264::Decoder`, FFmpeg, and OpenH264 (`just reference`).
   - Add Main-profile rows to `kodecs-h264-reference` / `just compression` so
     Main vs Constrained Baseline vs `x264-medium` BD-rate and speed are
     measured reproducibly, run `nix develop --command just ci` (including
     Verus `just verify`, or `snek` proofs if already ported), and check
     `just semver`.

## Hosts

- linux - `just ci`, Verus, `just reference`, and `just compression` run on Linux

## Related

- [Improve H.264 Constrained Baseline screen-content compression](/quest/m2/kodecs-h264-screen-content.md) - complementary Constrained Baseline ME/partition work
- [Cache half-pel reference planes, reuse complexity ME, and use a 64-bit BitWriter in kodecs-h264](/quest/m2/kodecs-h264-encoder-speed.md) - complementary encoder throughput work
- [Port the kodecs-h264 encoder to native Rattle](/quest/m2/rattle-port/kodecs-h264/encoder.md) - migrates Main/CABAC encoding into native Rattle if it lands in Rust first
- [Port kodecs-h264 CABAC and motion compensation to native Rattle](/quest/m2/kodecs-h264-cabac-mc-rattle.md) - sibling CABAC decoder engine in native Rattle
