# [L] Cache half-pel reference planes, reuse complexity ME, and use a 64-bit BitWriter in kodecs-h264

## Goal

Cut `kodecs-h264` single-thread 1080p/4K encoding time by eliminating repeated
6-tap FIR subpel filtering, the discarded full-resolution complexity ME pass,
bit-by-bit bitstream writing, and redundant aligned frame copies—while keeping
encoded bytes identical across any thread count and holding BD-rate steady or
better against `just compression`.

Non-goals: breaking `Encoder` public signatures (handled separately in
[#537](https://github.com/moq-dev/kodecs/issues/537)), multi-slice-per-thread
encoding, or frame threading.

## Plan

Decided 2026-12-25 (maintainer, `/quest-plan` runtime performance audit):

- ✅ Allow complexity/ME algorithmic changes that alter stream hashes vs current
  `main`, provided 1..N thread determinism is preserved and `just compression`
  shows no BD-rate regression (rejected: staying strictly bit-identical to
  current `main` and keeping the discarded full-resolution complexity pass).

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit — overriding the 2026-12-25 Rattle-first blocking decision):

- ✅ Unblock from [kodecs-h264's native Rattle port](/quest/m2/rattle-port/kodecs-h264/encoder.md) so half-pel plane caching, complexity ME reuse, the 64-bit `BitWriter`, and zero-copy aligned input can land in Rust now (or directly in Rattle if the port lands first) and be migrated cleanly into Rattle when the encoder ports (rejected: keeping encoder speed frozen behind the full Rattle port).

Measured single-thread baseline on Neoverse-V3 (`just compression speed camera-1080p 1`):
24.8 ms mean (35.2 ms max, 33.2 ms IDR) at 3000k; 30.0 ms mean (45.9 ms max,
43.0 ms IDR) at 6000k.

Work (in Rust today, or in the graduated Rattle encoder modules if already ported):

1. **Half-pel reference plane cache** (`kodecs-h264/src/encode/mod.rs`,
   `kodecs-h264/src/encode/macroblock/inter.rs`):
   - Precompute the three half-pel luma planes (`H`, `V`, `HV`) once per
     reference picture alongside the full-pel plane (~6.5 MB extra for 1080p,
     reused across frames on `self.reference`/`self.pic`).
   - Turn every half-pel search candidate in `inter::search` into a direct block
     load and every quarter-pel candidate into a single SIMD half-pixel average
     (`vrhadd`/`pavgb`) instead of invoking 6-tap FIR `mc::predict` ~20×/MB.
   - Keep the winning inter prediction in a 256 B scratch buffer during `code()`
     so testing `pred16x16` does not force `inter()` to recompute `mc::predict`.
2. **Eliminate discarded complexity ME work** (`kodecs-h264/src/encode/macroblock.rs`):
   - Reuse the motion vectors produced by `macroblock::complexity` as initial
     seeds for `inter::search` (and/or evaluate a 2× downsampled luma pass for
     complexity if it improves speed without hurting rate-control accuracy or
     BD-rate). Verify 1..N thread byte-identity and check PSNR/SSIM/VMAF BD-rate
     with `just compression` across all sources.
3. **64-bit `BitWriter` & word-wise `escape()`** (`kodecs-h264/src/syntax/write.rs`
   and `kodecs-h264/src/syntax/bits.rs`, or their graduated Rattle counterparts):
   - Replace `BitWriter`'s 1-bit-per-iteration loop and byte-by-byte
     `append()` with a `u64` bit accumulator flushing whole words, and pre-size
     + word-scan `escape()` (keeping Verus or Rattle MIR proofs intact).
4. **Zero-copy aligned input** (`kodecs-h264/src/encode/mod.rs`):
   - Borrow `frame: [PlaneRef<'_>; 3]` directly in `Encoder::encode` when plane
     dimensions are already multiples of 16 (and stride fits), falling back to
     the padded `self.src` copy only for unaligned edge dimensions.

Verify with `just ci` (including Verus `just verify`, or `snek` proofs if already ported), byte-identity across 1/2/4/8 threads,
`just compression` BD-rate table comparison, and before/after
`just compression speed camera-1080p 1,8,16`.

## Hosts

- linux - `just ci`, Verus, and `just compression` run on Linux

## Related

- [Port the kodecs-h264 encoder to native Rattle](/quest/m2/rattle-port/kodecs-h264/encoder.md) - migrates these speed optimizations into native Rattle if they land in Rust first
- [Improve H.264 Constrained Baseline screen-content compression](/quest/m2/kodecs-h264-screen-content.md) - orthogonal encoder quality work in `kodecs-h264`
- [#537](https://github.com/moq-dev/kodecs/issues/537) - unrelated breaking API change to report IDR flag from `Encoder::encode`
