# [M] Improve H.264 Constrained Baseline screen-content compression

## Goal

Close the bulk of `kodecs-h264`'s measured `screen-1080p` and `screen-720p`
Constrained Baseline BD-rate gap in `BENCHMARKS.md` (currently `+434.7%` PSNR /
`+533.7%` VMAF on `screen-1080p` and `+175.8%` / `+243.7%` on `screen-720p` vs
`x264-medium`, while `x264-medium-baseline` achieves `+15.6%` / `+13.8%` and
`+10.6%` / `+10.3%`), keeping Constrained Baseline (CAVLC) universal
compatibility, 1..N-thread byte identity, non-breaking public API, and strict
clean-room compliance (`AGENTS.md`), without regressing `camera` or `slides`
BD-rate or real-time encode latency.

Non-goals: Main profile / CABAC entropy coding (tracked separately in
[kodecs-h264-main-cabac-encode.md](/quest/m2/kodecs-h264-main-cabac-encode.md)),
half-pel plane caching / 64-bit `BitWriter` speedups
([kodecs-h264-encoder-speed.md](/quest/m2/kodecs-h264-encoder-speed.md)),
multi-reference picture buffers (`kodecs-h264/src/encode/mod.rs:135` keeps one
reference picture for low-latency IPPP), B-frames, or breaking `encode::Config`
signatures.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit):

- ✅ Add a dedicated Constrained Baseline screen-content compression quest
  running in parallel with
  [rattle-port/kodecs-h264/encoder.md](/quest/m2/rattle-port/kodecs-h264/encoder.md)
  (and split opt-in Main/CABAC encoding into a parallel `[M]` quest) so
  improvements land in Rust now and migrate cleanly into Rattle when the
  encoder ports.

Candidate bottlenecks in `kodecs-h264/src/encode/` today (to profile first,
since `screen-1080p` is `+434.7%` and `screen-720p` is `+175.8%` while
`kodecs-h264-harness/clips/sources.sh:87-98` scrolls 13 pt text by ~20 px/frame
in 1080p and ~14 px/frame in 720p):

1. **Short-range motion search & local minima**
   (`kodecs-h264/src/encode/macroblock/inter.rs:148-174`): `inter::search` runs
   only a 16-step single-pixel diamond from `[mvp, a, b, c, temporal, [0, 0]]`,
   which misses scrolls >16 px/frame (e.g. `screen-1080p`) and can stall in
   high-contrast text local minima even on shorter scrolls (`screen-720p`).
2. **16×16-only inter partitions** (`inter.rs:195`): `Coder::inter` only codes
   `Kind::Inter16x16`, forcing moving windows, cursors, and split-pane UI
   boundaries into high-residual macroblocks or intra modes.
3. **Screen-hostile skip and mode-decision heuristics**: sharp high-contrast
   text/edges and static UI regions need accurate RD mode/skip decisions
   without wasting bits on ringing residuals.

Work (in Rust today, or directly in native Rattle if `encoder.md` lands first;
strictly clean-room from ITU-T H.264, papers, and permissive OpenH264/edge264
only — never x264 or FFmpeg source):

1. **Profile `screen-1080p` and `screen-720p` bit allocation first**:
   - Measure where bits go on both `screen-1080p` and `screen-720p` (intra vs
     inter ratio, MV vs residual bits, local-minima ME misses, `probe_skip`
     rejection rates, and single-reference ceiling) using `just compression` so
     each change below targets the dominant measured loss rather than guessing.
2. **Wider / scroll-aware motion search**:
   - Extend whole-pixel ME beyond the 16-step unit diamond (e.g. coarse-to-fine
     / multi-scale or hexagonal + vertical/horizontal scroll probe over the
     row-parallel reference window, bounded by the row-sync dependency window
     so 1..N thread determinism stays exact).
   - Keep zero-MV / static-block early exit fast so static screen regions cost
     minimal CPU.
3. **Sub-16×16 inter partitions (`16×8`, `8×16`, and `8×8`)**:
   - Add `P_L0_L0_16x8`, `P_L0_L0_8x16`, and `P_8x8` (sub-MB `8x8` at minimum;
     evaluate `8x4`/`4x8`/`4x4` only if BD-rate justifies CPU cost, and enforce
     ITU-T H.264 Table A-1's `MaxMvsPer2Mb` limit across consecutive
     macroblocks whenever sub-`8x8` partitions are enabled so signalled level
     compliance holds) in `encode/macroblock/inter.rs`, `encode/cavlc.rs`, and
     `Coded::store` (updating `Motion` per-4×4 block vectors and deblocking
     boundary strength accurately so decoder reconstruction remains bit-exact).
4. **Screen-aware RD & skip tuning**:
   - Tune lambda / `probe_skip` / early-exit and intra vs inter mode thresholds
     based on step 1's profile so `screen-1080p` and `screen-720p` BD-rates
     drop dramatically while `camera` and `slides` hold steady or improve and
     1080p encode speed stays real-time.
5. **Verification**:
   - Verify bit-exact reconstruction parity against `kodecs-h264::Decoder`,
     FFmpeg, and OpenH264 (`just reference`), deterministic byte identity
     across 1/2/4/8 threads, `just ci` (including Verus `just verify`, or
     `snek` proofs if already ported), and report before/after
     `just compression` BD-rate and `just compression speed` tables across all
     6 sources in PR `## Validation`.

## Hosts

- linux - `just ci`, Verus, `just reference`, and `just compression` run on Linux

## Related

- [Add opt-in Main profile (CABAC) encoding to kodecs-h264](/quest/m2/kodecs-h264-main-cabac-encode.md) - orthogonal CAVLC-to-CABAC compression gain
- [Cache half-pel reference planes, reuse complexity ME, and use a 64-bit BitWriter in kodecs-h264](/quest/m2/kodecs-h264-encoder-speed.md) - complementary encoder throughput work
- [Port the kodecs-h264 encoder to native Rattle](/quest/m2/rattle-port/kodecs-h264/encoder.md) - migrates these encoder improvements into native Rattle if they land in Rust first
