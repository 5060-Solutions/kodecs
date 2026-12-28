# [S] Fix kodecs-h264 Rate::Variable quality plateau on camera-1080p

## Goal

Add a deterministic `Rate::Variable` bitrate-sweep table to
`kodecs-h264-reference/examples/compression.rs`, diagnose why
`kodecs-h264/src/encode/rate.rs` stalls or regresses in quality from 5 to 9
Mbit/s on `camera-1080p` in both Constrained Baseline and Main profiles, and
fix the rate-control root cause across all reference sources (`camera`,
`screen`, `slides`, 720p and 1080p) and both profiles without regressing
`Rate::Constant` VBV compliance, `set_rate` in-place retuning, or
`screen`/`slides` quality.

If diagnosis shows an unavoidable tradeoff that materially regresses
`Rate::Constant` steadiness or `screen`/`slides` quality, escalate that choice
to the maintainer rather than shipping a regression (or document the measured
tradeoff once settled).

Non-goals: folding `kodecs-h264` into `Mode::Live` (whose one-frame buffer
contract mismatches `kodecs-h264`'s one-second leaky bucket), changing the
public `Rate` API, adding lookahead/B-frames/VOD rate control, or porting
`rate.rs` to native Rattle in this quest.

## Plan

Decided 2026-12-27 (`/quest-import` triage of
[#737](https://github.com/moq-dev/kodecs/issues/737)):

- ✅ Track as a standalone `[S]` quest in `m1` (user-visible rate-control bug,
  unblocked ahead of the `kodecs-h264` Rattle port per
  [rattle-port/README.md](/quest/m2/rattle-port/README.md)) to add a dedicated
  `Rate::Variable` sweep table to `compression.rs`, diagnose `rate.rs` from
  per-picture telemetry, and fix the root cause (rejected: fixing directly
  without a deterministic sweep and root-cause diagnosis; deferring behind the
  Rattle port; folding `kodecs-h264` into `Mode::Live` despite the one-frame
  vs. one-second VBV buffer mismatch).

On `camera-1080p` (`inputs/h264-sources.txt:12`, 60 frames at 24 fps, ~2.5 s),
`Rate::Variable` hits the requested bitrate from 5 to 14 Mbit/s, but quality
stalls and SSIM regresses between 5 and 9 Mbit/s (Constrained Baseline: 40.21
dB / 0.9455 at 5 Mbit/s, 40.72 / 0.9483 at 7, 40.65 / 0.9449 at 8, 40.72 /
0.9442 at 9; Main: 40.85 / 0.9509 at 5, 41.32 / 0.9536 at 7, 41.36 / 0.9523 at
8, 41.51 / 0.9529 at 9), while 10–14 Mbit/s resumes climbing.

1. **Add a `Rate::Variable` bitrate-sweep mode to
   `kodecs-h264-reference/examples/compression.rs`**:
   - Keep `Mode::Live` unchanged (`kodecs-h264-reference/src/lineup.rs:32-34`
     and `kodecs-h264-harness/src/kodecs.rs:193-197` intentionally reject
     `kodecs-h264` under a one-frame buffer).
   - Add a dedicated sweep subcommand (alongside `speed`, supporting default,
     `--markdown`, and `--json` output, and updating the module doc comment and
     `just/nightly.just:39-45` comment) covering a multi-rung `Rate::Variable`
     ladder that includes 5–14 Mbit/s on `>720p` sources (and scaled rungs on
     `<=720p`) across both `Profile::ConstrainedBaseline` and `Profile::Main`,
     with the midpoint IDR at `source.frames.len() / 2` matching `speed()`
     (`kodecs-h264-reference/examples/compression.rs:124-187`).
   - Report target bitrate, achieved bitrate, PSNR, SSIM, VMAF, and stream hash
     per rung. Because `kodecs-h264` is bit-for-bit deterministic across runs
     and thread counts, run a single pass per rung (multi-trial averaging is
     only needed for wall-clock timing in `speed()`).

2. **Diagnose the 5–9 Mbit/s plateau in `kodecs-h264/src/encode/rate.rs`**:
   - Inspect per-picture QP, complexity, predicted vs. actual bits, `room()` /
     retries (`kodecs-h264/src/encode/mod.rs:365-425`), and leaky-bucket `fill`
     across 5–10 Mbit/s on `camera-1080p` (including both IDR frames at frame 0
     and frame 30) in both profiles.
   - Test concrete hypotheses from telemetry rather than assuming:
     - `scale(qp)` using `sqrt(Qstep)` (~6%/QP) vs. steeper high-rate bit
       sensitivity (`kodecs-h264/src/encode/rate.rs:41-44`),
     - `DECAY = 0.5` model forgetting rate (`rate.rs:54`, `77-80`),
     - asymmetric QP step clamping (`STEP = 4` down, unbounded up;
       `rate.rs:46-48`, `155`),
     - IDR `space / 4.0` budgeting, `KEY_OFFSET = 3`, and initial
       `Model::new(1.0)` / `Model::new(0.5)` (`rate.rs:50-52`, `124-127`,
       `154`),
     - confirm whether `au_bits` `MinCR` caps
       (`kodecs-h264/src/encode/mod.rs:667-673`) bind at 5–9 Mbit/s (Level 4.0
       at 1080p24 allows ~6.27 Mbit IDR / ~7.86 Mbit P, well above 9 Mbit/s at
       24 fps).

3. **Fix the root cause in `kodecs-h264/src/encode/rate.rs`**:
   - Follow strict clean-room rules (`AGENTS.md`: never read x264, FFmpeg, or
     other copyleft codec source).
   - Keep `rate.rs` small, deterministic, and pure so it ports cleanly into
     native Rattle in
     [encoder.md](/quest/m2/rattle-port/kodecs-h264/encoder.md).
   - Escalate to the maintainer instead of merging a regression if fixing the
     plateau materially degrades `Rate::Constant` steadiness or
     `screen`/`slides`/`camera-720p` quality.

4. **Add regression tests and verify**:
   - Extend `kodecs-h264/src/encode/test.rs:703-878`
     (`rate_control_{still,pan,noise,cut}`, `retunes_in_place`) and/or
     `kodecs-h264-reference/tests/encode.rs:283-331` (`kodecs_rate`) to assert
     monotonic quality/QP progression on higher `Rate::Variable` bitrates while
     preserving `Rate::Constant` VBV compliance and `set_rate` in-place
     retuning accuracy.
   - Run the new `just compression` sweep across `camera`, `screen`, and
     `slides` (720p and 1080p, both profiles), `just reference`, and
     `nix develop --command just ci`.

## Hosts

- linux - `just ci`, `just reference`, and `just compression` run on Linux

## Closes

- [#737](https://github.com/moq-dev/kodecs/issues/737)

## Related

- [Port the kodecs-h264 encoder to native Rattle](/quest/m2/rattle-port/kodecs-h264/encoder.md) - will migrate landed `rate.rs` fixes and tests into native Rattle
- [#733](https://github.com/moq-dev/kodecs/pull/733) - encoder speed work whose measurements uncovered the plateau on pre-#733 `main`
- [#362](https://github.com/moq-dev/kodecs/issues/362) - live bitrate retuning use case expecting higher bitrates to improve picture quality
