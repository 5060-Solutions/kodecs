# kodecs-aec

Allocation-free audio front-end DSP for ten-millisecond planar `f32` frames.

`kodecs-aec` supports 16, 32, and 48 kHz planes, one or two channels, DC blocking,
near-perfect two- and three-band splitting and synthesis, 16/32/48 kHz frame
resampling, and a continuous soft-knee limiter with bounded look-ahead. Render and
capture each have their own rate and channel count. Every processing method uses
caller-owned buffers and rejects non-finite input before committing state.

## Latency and response

`AudioProcessor::process_capture` delays its input by the filter bank and the
limiter's one-millisecond look-ahead:

| Capture rate | Filter bank | Limiter | Total |
| --- | --- | --- | --- |
| 16 kHz | none | 1 ms | 1 ms |
| 32 kHz | 3.94 ms (126 samples) | 1 ms | 4.94 ms |
| 48 kHz | 3.94 ms (189 samples) | 1 ms | 4.94 ms |

Splitting then synthesizing reproduces a full-scale signal, delayed, to within one
16-bit PCM step rather than exactly. The DC blocker is two 60 Hz one-pole high-pass
filters and applies only to capture.

`Resampler` reuses the bank's low band, so downsampling then upsampling also takes
3.94 ms. Its response is flat up to 7 kHz, is 3 dB down at 8 kHz in each direction,
and rolls off until about 9 kHz. What a downsampler passes between 8 and 9 kHz folds
into 7 to 8 kHz. The bank cancels that alias when it synthesizes all bands, but a
resampler alone can't, so it is not transparent in the top 1 kHz of a 16 kHz stream.

Capture and render reject samples above `f32::MAX / 2048` with `Error::OutOfRange`,
which leaves the filters room to sum without overflow.

## Verification

The numerical kernels in `src/*.rt` are translated by `snek`. Rattle proves
bounds, integer arithmetic, and termination for those kernels. The Rust shell
checks the public frame contract, finite inputs, and state transactional behavior.
Numerical response and reconstruction properties are checked by the harness.

This crate is unreleased while the AEC3, NS, AGC2, and evaluation quests land.
It is BSD-3-Clause licensed. See `LICENSE`.
