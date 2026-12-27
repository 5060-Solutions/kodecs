# [M] Parse H.264 slice headers zero-alloc via streaming EBSP reader and drop VA-API double-framing

## Goal

`kodecs-h264::Parser::parse_unit` reads slice headers directly from raw EBSP
bytes with zero heap allocation and O(header) work, and `kodecs-vaapi` frames
and parses each H.264 NAL unit once without double-framing—making keyframe
slice-header parsing orders of magnitude faster for hardware decoders and
downstream `moq-mux` TS ingest with zero public API break.

Non-goals: rewriting hand-written `kodecs-h265` ahead of its Rattle graduation
([#539](https://github.com/moq-dev/kodecs/issues/539))—H.265/RBSP streaming is
tracked upstream in [kixel-ai/rattle2#290](https://github.com/kixel-ai/rattle2/issues/290).

## Plan

Decided 2026-12-25 (maintainer, `/quest-plan` runtime performance audit):

- ✅ Validate header-only via a streaming EBSP reader in `kodecs-h264::Parser`
  (matching `kodecs-h265` and `kodecs-h264::Decoder`, which validate slice data
  during decode) rather than keeping full-NAL body emulation validation in
  `Parser` (rejected: zero-alloc full-NAL SWAR validation, which stays
  O(payload)).
- ✅ Leave `kodecs-h265` untouched ahead of
  [#539](https://github.com/moq-dev/kodecs/issues/539) and file the RBSP
  streaming change in [kixel-ai/rattle2#290](https://github.com/kixel-ai/rattle2/issues/290)
  (rejected: duplicating work in hand-written `kodecs-h265`).

Decided 2026-12-27 (maintainer, `/quest-plan` first-principles audit — overriding the 2026-12-25 Rattle-first blocking decision):

- ✅ Unblock from [kodecs-h264's syntax Rattle port](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md) so zero-alloc streaming EBSP slice-header parsing and VA-API double-framing removal can land in Rust now (keeping Verus proofs green, or directly in Rattle if `syntax-and-transforms.md` lands first) and migrate cleanly into Rattle when `kodecs-h264` syntax ports (rejected: keeping IDR slice-header allocations frozen behind the Rattle port).

Root causes:

- `kodecs-h264/src/syntax/parser.rs:189` calls `unescape(nal.payload, self.max_bytes)?`
  on every `Slice | SliceIdr | SliceDpa` NAL (100 KB–2 MB on 1080p/4K IDRs),
  which heap-allocates `Vec::with_capacity(ebsp.len())` (crossing glibc's 128 KB
  `M_MMAP_THRESHOLD` → `mmap` + minor faults + `munmap`) and executes a scalar
  byte-by-byte `out.push(byte)` loop over the whole slice payload just to read a
  ~15–30 B header before dropping the `Vec`. Lines `184` and `207` also unescape
  and discard entire `Other`/unsupported NAL payloads.
- `kodecs-vaapi/src/decode.rs:634, 655` frames each NAL with `next_nalu` and
  then re-frames the same bytes inside `self.parser.next`. (Keep the
  `access_unit.windows(3).any(|w| w == [0, 0, 1])` guard at `:525`—it
  short-circuits on valid Annex-B input and rejects length-prefixed AVCC input,
  tested by `an_access_unit_without_a_start_code_is_an_error`.)

Work:

1. In `kodecs-h264/src/syntax/bits.rs` (keeping Verus bounds proofs intact) — or
   in the graduated Rattle `rbsp` / `kodecs-h264` parser if already ported
   (aligned with [kixel-ai/rattle2#290](https://github.com/kixel-ai/rattle2/issues/290)) —
   add a zero-allocation streaming EBSP bit reader that strips `00 00 03`
   emulation-prevention bytes on the fly (rejecting illegal `00 00 00/01/02`
   and `00 00 03 [>3]` sequences encountered within the header) inside a fast
   refill loop, touching only the bytes consumed by `SliceHeader::pps_id` /
   `SliceHeader::parse`.
2. Switch `Parser::parse_unit` to use the streaming EBSP reader for
   `Slice | SliceIdr | SliceDpa` and skip dead full-payload `unescape()` on
   `Other` and unsupported partition NALs (keeping byte-budget checks intact).
   Update any parser unit tests that assumed `Parser` rejected corrupt emulation
   bytes past the slice header, documenting the header-only contract alongside
   `kodecs-h265`.
3. In `kodecs-vaapi/src/decode.rs`, eliminate the `next_nalu` + `self.parser.next`
   double-framing (`:634, 655`) by framing each NAL once and feeding it directly
   to `Parser::parse_unit` (or `self.parser.next` alone), while keeping the
   no-start-code error guard (`:525`) and the Level 6.2 `Parser` budget intact.
4. Keep `nix develop --command just ci` (including Verus `just verify`, or
   `snek` proofs if already ported) green, and add a benchmark measuring
   1080p/4K IDR slice-header parsing before and after.

## Hosts

- linux - `just ci` and Verus run on Linux

## Related

- [Port kodecs-h264 syntax and transforms to native Rattle](/quest/m2/rattle-port/kodecs-h264/syntax-and-transforms.md) - migrates the streaming EBSP reader into Rattle if this lands in Rust first
- [kixel-ai/rattle2#290](https://github.com/kixel-ai/rattle2/issues/290) - matching streaming EBSP reader in `rattle/rbsp` for `kodecs-h265`
- [#539](https://github.com/moq-dev/kodecs/issues/539) - Rattle graduation of `kodecs-h265` and `rbsp`
