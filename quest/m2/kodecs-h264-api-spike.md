# [L] Spike: Add typed decode_access_unit, shared Yuv420, borrowed Parser units, and IDR reporting to kodecs-h264

## Goal

Implement as a breaking spike and evaluate while and after implementing whether adding `Decoder::decode_access_unit` with typed picture-loss/abandoned-tag reporting (closing [moq-dev/kodecs#451](https://github.com/moq-dev/kodecs/issues/451)), replacing panicking `Picture::plane(usize)` and `[PlaneRef; 3]` with shared `Yuv420<'a>`, having `Parser`'s `Unit<'a>` borrow trimmed `raw: &'a [u8]` plus `Clone` on `Parser` (and handling base-layer skipping of extension NAL units), and returning whether an encoded picture is an IDR from `Encoder::encode` (closing [moq-dev/kodecs#537](https://github.com/moq-dev/kodecs/issues/537)) deletes ~80 LOC of bit-peeking and shadow state in `moq-video` and removes redundant NAL framing in `kodecs-vaapi` while keeping Verus proofs green (or Rattle MIR proofs if already ported).

Build the full breaking change in a draft PR (no compatibility shims), verify against `kodecs-vaapi`, `kodecs-mpegts`, and `moq-video` (via an untracked `[patch.crates-io]` override, never committed) plus `just ci` (including Verus `just verify`, or `snek` proofs if already ported), report the real before/after diff (net LOC delta, bug classes eliminated, and any friction discovered), and pause at a `Maintainer:` decision under PR `## Waiting` before merging (`!`) or dropping (never auto-merge).

Non-goals: changing encoder compression/rate control, or changing `kodecs-h265` ([moq-dev/kodecs#539](https://github.com/moq-dev/kodecs/issues/539)).

## Plan

Decided 2026-12-24 (maintainer, `/quest-plan` API audit):

- ✅ Run as a breaking spike and evaluate the implemented shape + `moq-video`/`kodecs-vaapi` diffs before merging or dropping (rejected: dropping; keeping compatibility shims).
- ✅ Batch [moq-dev/kodecs#537](https://github.com/moq-dev/kodecs/issues/537) (`Encoder::encode` IDR flag) into this breaking release so `kodecs-h264` takes one breaking bump instead of multiple (rejected: leaving `#537` separate).
- ✅ Settled 2026-12-24 (maintainer, `/quest-plan` audit): return `Result<encode::Encoded, Error>` with `#[non_exhaustive] pub struct Encoded { pub keyframe: bool }` from `Encoder::encode`, keeping the caller-owned `out: &mut Vec<u8>` buffer (rejected: plain `Result<bool, Error>`; returning `Vec<u8>` inside `Encoded`), and expose a dedicated `decode::Error` (wrapping syntax `crate::Error` with `source()`) classifying `PictureLoss` vs `Stream`/`Unsupported` at the SPS vs slice decode site (rejected: adding `is_picture_loss()` on `crate::Error`).
- ✅ Settled 2026-12-27 (maintainer, `/quest-plan` first-principles audit — overriding the 2026-12-25 Rattle-first blocking decision): unblock this spike to land in Rust now (keeping Verus proofs green, or Rattle MIR proofs if the port lands first) and migrate the settled API shape into Rattle when [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md) and [encoder](/quest/m2/rattle-port/kodecs-h264/encoder.md) port `kodecs-h264` (rejected: keeping this spike frozen behind the full `kodecs-h264` Rattle port).
- ✅ Settled 2026-12-25 (maintainer-delegated, `/quest-plan` untrusted-media audit): enforce at most one coded picture per access unit in `decode_access_unit` and evaluate lowering `Config::default().max_level` from `Level::L6_2` here rather than in non-breaking `m1` (rejected: breaking `Config::default().max_level` in `m1`).
- ✅ Settled 2026-12-26 (maintainer, `/quest-import` [#653](https://github.com/moq-dev/kodecs/issues/653)): evaluate NV12 I/O support alongside `Yuv420<'a>` here rather than inside a workspace-wide `kodecs-media` crate (rejected: creating `kodecs-media` for shared frame types; ignoring NV12 altogether).

Changes to build and evaluate:

1. **Typed access-unit decode & loss reporting** (`kodecs-h264/src/decode/decoder.rs`, closing [#451](https://github.com/moq-dev/kodecs/issues/451)):
   - Introduce a dedicated `decode::Error` (wrapping syntax `crate::Error` and implementing `std::error::Error` with `source()`) classifying failures at the SPS vs slice decode site into `PictureLoss` vs `Stream`/`Unsupported` (so SPS `level_idc` `Error::Range` / `Unsupported` / `MaxLevel` are never conflated with recoverable slice damage).
   - Add `Decoder::decode_access_unit(&mut self, annex_b: &[u8], tag: u64) -> Result<AccessUnit, decode::Error>` (keep `Decoder::unit(tag)` for piece-by-piece NAL streaming, sharing `decode::Error`'s classification). Enforce at most one coded picture per access unit inside `decode_access_unit` (stopping multi-picture skip-slice amplification at the API boundary) and evaluate lowering `Config::default().max_level` from `Level::L6_2` (e.g. to `Level::L5_1` or `Level::L5_2`) so callers omitting `max_level` do not inherit an 8K / 1.3 GB DPB ceiling by default.
   - Report abandoned/lost picture tags directly on `AccessUnit` and `flush()` (using the `self.building` tag `Decoder` already tracks), so `moq-video/src/decode/backend/kodecs_h264.rs:135-225` deletes its `nal[1] & 0x80` bit-peeking, 9-variant `Error` matching, and shadow `held`/`keyframe_lost` state.
2. **Shared typed `Yuv420<'a>`** (`kodecs-h264/src/decode/picture.rs:172-270`, `kodecs-h264/src/encode/mod.rs:288`):
   - Replace panicking `Picture::plane(usize)` and `Encoder::encode`'s positional `[PlaneRef<'_>; 3]` with a shared typed `Yuv420<'a> { pub y: PlaneRef<'a>, pub cb: PlaneRef<'a>, pub cr: PlaneRef<'a> }` (e.g., `Picture::planes(&self) -> Yuv420<'_>`, plus `y()`/`cb()`/`cr()` if helpful, and `Encoder::encode(&mut self, frame: Yuv420<'_>, ...)`).
   - Also evaluate whether `Encoder::encode` (and/or `Picture`) should support NV12 alongside `Yuv420<'a>`: `kodecs-h264` internally stores padded planar `[Plane; 3]` (`kodecs-h264/src/decode/picture.rs:97-105`), so NV12 decode output would still require chroma interleave unless MC/intra/deblock kernels change, whereas `Encoder::load` (`kodecs-h264/src/encode/mod.rs:462-488`) already copies rows into macroblock-padded planar `self.src.planes` and could deinterleave NV12 chroma in that pass without an extra caller buffer.
3. **Report IDR from `Encoder::encode`** (`kodecs-h264/src/encode/mod.rs:288`, closing [#537](https://github.com/moq-dev/kodecs/issues/537)):
   - Return `Result<encode::Encoded, Error>` where `#[non_exhaustive] pub struct Encoded { pub keyframe: bool }`, keeping the caller-owned `out: &mut Vec<u8>` buffer (matching `kodecs_vaapi::encode::Encoded::keyframe` and `kodecs-nvenc` conventions) so `moq-video/src/encode/backend/kodecs_h264.rs` deletes its Annex-B keyframe scan. Set `keyframe: true` on the first frame and whenever `key` forces an IDR, and test that `keyframe` matches actual NAL unit type 5 in `out`.
4. **Borrowed `Unit<'a>` and `Clone` on `Parser`** (`kodecs-h264/src/syntax/parser.rs:48,120-210`, or its graduated Rattle counterpart if landed first):
   - Have `Unit<'a>` borrow the trimmed NAL slice `raw: &'a [u8]` (keeping Verus or Rattle MIR proofs intact) and derive `Clone` on `Parser` (and `StoredPps`).
   - Note: `Parser::parse_unit` currently returns `Err(Error::Unsupported)` for `SliceDpb | SliceDpc | SliceExt | SliceDepth` (`parser.rs:183`), whereas `kodecs-vaapi/src/decode.rs:640-677` frames each unit first so it can skip those non-base-layer NAL units (keeping SVC/MVC base-layer streams decodable) while still failing on `SliceDpa`. To eliminate `kodecs-vaapi`'s double Annex-B framing without regressing SVC/MVC streams, evaluate returning `SliceDpb`/`SliceDpc`/`SliceExt`/`SliceDepth` as a skippable `Unit` variant (e.g., `Unit::Unsupported { nal, raw }` or `Unit::Other(NaluType)` for extensions, preserving base-layer skipping while keeping `Parser`'s existing error behavior for callers that want refusal) versus keeping `kodecs-vaapi`'s type pre-filter with a single-pass `Parser::parse_with_budget` / `parse` entry point.
5. **Verify & evaluate**:
   - Update workspace dependents (`kodecs-vaapi`, `kodecs-mpegts`, `kodecs-h264-harness`, `kodecs-h264-reference`, fuzz targets) and run `nix develop --command just ci` (including Verus `just verify`, or `snek` proofs if already ported) and `just reference`.
   - Port `moq-video` (`decode/backend/kodecs_h264.rs`, `encode/backend/kodecs_h264.rs`) and `moq-mux` locally via an untracked `[patch.crates-io]` override to verify the real deletion and check every edge case (leading pictures before initial keyframe, open GOP, incomplete trailing AU at flush).
   - Report in the draft PR: net LOC delta (`kodecs` + `moq`), before/after call-site snippets, Verus / Rattle proof impact, bug classes eliminated, an NV12 keep/drop verdict for `Encoder::encode` and `Picture`, and any friction discovered, then pause under PR `## Waiting` with a `Maintainer:` keep/revise/drop decision.

## Hosts

- linux - `just ci`, Verus, and `just reference` run on Linux

## Closes

- [#451](https://github.com/moq-dev/kodecs/issues/451)
- [#537](https://github.com/moq-dev/kodecs/issues/537)

## Related

- [decoder core](/quest/m2/rattle-port/kodecs-h264/decoder-core.md) - migrates this API shape to native Rattle if it lands in Rust first
- [encoder](/quest/m2/rattle-port/kodecs-h264/encoder.md) - migrates the `Encoder::encode` IDR/Yuv420 shape to native Rattle if it lands in Rust first
- [moq-dev/moq#14160](https://github.com/moq-dev/moq/issues/14160) - downstream `moq-video` `KodecsH264` `max_level` and single-picture access-unit fix
- [#653](https://github.com/moq-dev/kodecs/issues/653) - closed umbrella issue that motivated the NV12 evaluation note here
