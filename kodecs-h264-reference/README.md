# kodecs-h264-reference

OpenH264 (upstream's build from Nix, loaded from the `.#reference` shell's `KODECS_OPENH264`) and FFmpeg's
libavcodec as reference H.264 decoders for kodecs-h264, behind
[`kodecs-h264-harness`](../kodecs-h264-harness)'s `Decoder` trait, and x264 and OpenH264 as
reference encoders behind its `Encoder` trait, with libvmaf to score them. x264 and libvmaf are
nixpkgs' builds, bound with bindgen and linked from the `.#reference` shell.
FFmpeg also supplies the reference HEVC parser for kodecs-h265.

This unpublished crate sits outside the workspace's default members. On Linux, `just ci`
lints it in the `.#reference-build` shell, which leaves out OpenH264. Nightly runs
`just reference` to lint and test it with OpenH264.

- `tests/conformance.rs` checks both H.264 reference decoders against every conformance stream, each with the exact
  list of streams it fails, so one that starts passing fails the test too. Its `ffmpeg` test
  checks kodecs-h264-harness's `order.txt`, which `examples/order.rs` writes.
- `fuzz/`'s `differential` target feeds the same bytes to kodecs-h264's decoder and to
  FFmpeg failing on every error it detects, and fails where the stream keeps to the tools
  kodecs-h264 decodes, both decode it, and kodecs-h264's pictures differ; on any stream it
  still fails on a kodecs-h264 panic. Its body is `fuzz::differential`; `tests/differential.rs`
  replays its checked-in corpus.
- `h265_differential` compares selected picture properties that kodecs-h265 and FFmpeg
  derive from parameter sets and independent slice segment headers.
  `tests/h265_differential.rs` replays its corpus.
- `tests/clips.rs` checks that every benchmark capture is in kodecs-h264's scope and that
  kodecs-h264 produces the same pictures in the same order as FFmpeg. It also compares
  OpenH264 with FFmpeg and checks the exact list of captures OpenH264 decodes incorrectly.
- `benches/decode.rs` times each decoder over the same streams, a few conformance streams and
  every capture, with
  [swole](https://github.com/kixel-ai/swole), recording each picture's latency from its last
  input byte: `just bench -- -p kodecs-h264-reference`.
- `tests/encode.rs` encodes every raw source with x264 (each preset, Constrained Baseline and its
  own High tools, threads by frame and sliced), OpenH264 (one thread, and a slice each on four),
  both with every picture intra at a fixed QP, and kodecs-h264 in both profiles (intra and P, at the ends of the QP
  ladder, and at QP 0, where `I_PCM` codes what overflows; and `kodecs_rate`, both bitrate modes on
  the camera and screen sources, printing each one's achieved bitrate and PSNR with
  `--nocapture`). Every encode must be in kodecs-h264's
  scope. The test checks that FFmpeg, OpenH264, and kodecs-h264 decode each stream bit for bit to
  the encoder's reconstruction or, for OpenH264's encodes, to FFmpeg's pictures.
- `lineup` names what the encoder benchmarks compare, at matched settings: live
  (`lineup::Mode::Live`), x264 at `ultrafast`, `veryfast`, and `medium`, tuned `zerolatency`, and
  OpenH264 at a bitrate ladder per source. Both P pictures (`Mode::LiveQp`) and all-intra
  (`Mode::Intra`) compare those encoders plus Constrained Baseline x264 `medium` and
  kodecs-h264 in both profiles on one thread at QPs 22, 27, 32, and 37. Both x264 and OpenH264 disable
  automatic scene cuts so each P curve uses one initial IDR, even across slide changes.
- `benches/encode.rs` times each on the 1080p sources, live on one thread and on every core, and
  both fixed-QP modes on one thread, recording each frame's latency to its first and last encoded byte:
  `just bench -- -p kodecs-h264-reference --features encode-bench --bench encode`, after one
  `just fetch` (or `just reference`) for the raw sources, which `just bench` leaves out. Its
  `encode-bench` feature keeps it out of `--benches`, and so out of Nightly, which tracks decoder
  speed and latency only.
- `examples/compression.rs` prints each one's BD-rate against x264 `medium`, by PSNR, SSIM, and
  VMAF, on every source in all three modes. `just compression live-qp camera` selects the
  fixed-QP P curves for the camera sources. It is deterministic per build, and
  swole would redo its encodes in every pass, so it stays out of the benches.
  `just compression speed` instead prints kodecs-h264's own time a picture, bitrate, and PSNR in
  each profile at live bitrates.
  `just compression variable [source]` sweeps `Rate::Variable` from 5 to 14 Mbit/s on 1080p
  sources and scales the ladder by picture area on 720p sources.

## Rate-control evidence

The pre-fix measurements below use the quarter-window initial-IDR budget from `fb911694^`. They
are the camera-1080p stream's frame 0 and requested frame 30. `planned` is the budget before the
picture, `actual` is the coded access unit, and `fill` is the leaky-bucket fill before the picture.
The first camera IDR consumes more than its plan at every rung, while the midpoint IDR inherits
that debt.

| Profile | Target | IDR | QP | Planned bits | Actual bits | Fill before |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| ConstrainedBaseline | 5 Mb/s | 0 | 20 | 1,250,000 | 1,932,696 | 0 |
| ConstrainedBaseline | 5 Mb/s | 30 | 29 | 1,142,258 | 619,160 | 430,968 |
| ConstrainedBaseline | 6 Mb/s | 0 | 16 | 1,500,000 | 3,459,144 | 0 |
| ConstrainedBaseline | 6 Mb/s | 30 | 32 | 1,293,380 | 473,000 | 826,480 |
| ConstrainedBaseline | 7 Mb/s | 0 | 14 | 1,750,000 | 4,417,056 | 0 |
| ConstrainedBaseline | 7 Mb/s | 30 | 33 | 1,457,894 | 430,304 | 1,168,424 |
| ConstrainedBaseline | 8 Mb/s | 0 | 11 | 2,000,000 | 6,145,832 | 0 |
| ConstrainedBaseline | 8 Mb/s | 30 | 34 | 1,578,122 | 397,560 | 1,687,512 |
| ConstrainedBaseline | 9 Mb/s | 0 | 9 | 2,250,000 | 7,497,992 | 0 |
| ConstrainedBaseline | 9 Mb/s | 30 | 34 | 1,728,526 | 397,560 | 2,085,896 |
| ConstrainedBaseline | 10 Mb/s | 0 | 8 | 2,500,000 | 8,051,816 | 0 |
| ConstrainedBaseline | 10 Mb/s | 30 | 32 | 1,965,936 | 473,000 | 2,136,256 |
| Main | 5 Mb/s | 0 | 20 | 1,250,000 | 1,821,624 | 0 |
| Main | 5 Mb/s | 30 | 28 | 1,153,884 | 588,952 | 384,464 |
| Main | 6 Mb/s | 0 | 16 | 1,500,000 | 3,275,672 | 0 |
| Main | 6 Mb/s | 30 | 32 | 1,296,496 | 396,280 | 814,016 |
| Main | 7 Mb/s | 0 | 14 | 1,750,000 | 4,127,568 | 0 |
| Main | 7 Mb/s | 30 | 31 | 1,491,260 | 446,944 | 1,034,960 |
| Main | 8 Mb/s | 0 | 11 | 2,000,000 | 5,677,632 | 0 |
| Main | 8 Mb/s | 30 | 32 | 1,621,440 | 396,280 | 1,514,240 |
| Main | 9 Mb/s | 0 | 9 | 2,250,000 | 6,849,872 | 0 |
| Main | 9 Mb/s | 30 | 32 | 1,779,678 | 396,280 | 1,881,288 |
| Main | 10 Mb/s | 0 | 8 | 2,500,000 | 7,348,888 | 0 |
| Main | 10 Mb/s | 30 | 30 | 1,999,174 | 485,288 | 2,003,304 |

The camera-720p Variable sweep below compares the quarter-window pre-fix run with the steeper low-QP IDR-model run. Values are whole-stream PSNR in dB and SSIM.

| Target | CB PSNR before → after | CB SSIM before → after | Main PSNR before → after | Main SSIM before → after |
| ---: | ---: | ---: | ---: | ---: |
| 2.22 Mb/s | 38.5728 → 38.572782 | 0.946439 → 0.946439 | 39.3985 → 39.398472 | 0.954627 → 0.954627 |
| 2.67 Mb/s | 39.3589 → 39.358903 | 0.954130 → 0.954130 | 40.1377 → 40.137696 | 0.960843 → 0.960843 |
| 3.11 Mb/s | 39.8497 → 39.969266 | 0.958373 → 0.959433 | 40.6294 → 40.707020 | 0.964445 → 0.964879 |
| 3.56 Mb/s | 40.3179 → 40.583758 | 0.962171 → 0.963900 | 41.0468 → 41.277897 | 0.967305 → 0.968638 |
| 4.00 Mb/s | 40.6272 → 41.076907 | 0.964415 → 0.967460 | 41.3540 → 41.711232 | 0.969174 → 0.971229 |
| 4.44 Mb/s | 40.8787 → 41.383413 | 0.966197 → 0.969182 | 41.5735 → 42.034421 | 0.970448 → 0.972820 |
| 5.33 Mb/s | 42.0823 → 42.082279 | 0.973006 → 0.973006 | 42.5427 → 42.642654 | 0.975262 → 0.975621 |
| 6.22 Mb/s | 42.8128 → 42.675261 | 0.976322 → 0.975740 | 43.1751 → 43.113138 | 0.977786 → 0.977579 |

The Constant midpoint comparison uses the same target ladder's midpoint and includes both camera
resolutions. It shows the IDR-model change does not lower the still-buffered quality guard's
camera baselines.

| Source | Profile | Target | PSNR before → after | SSIM before → after |
| --- | --- | ---: | ---: | ---: |
| camera-720p | ConstrainedBaseline | 3.56 Mb/s | 40.3179 → 40.583758 | 0.962171 → 0.963900 |
| camera-720p | Main | 3.56 Mb/s | 41.0468 → 41.277897 | 0.967305 → 0.968638 |
| camera-1080p | ConstrainedBaseline | 8.00 Mb/s | 39.7134 → 41.151852 | 0.944876 → 0.954692 |
| camera-1080p | Main | 8.00 Mb/s | 40.8429 → 41.656953 | 0.952934 → 0.958051 |
