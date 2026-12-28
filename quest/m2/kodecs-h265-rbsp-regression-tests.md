# [S] Restore H.265 and RBSP regression inputs and SIMD tests

## Goal

Restore the regression coverage left behind in `kixel-ai/rattle2` when
`kodecs-h265` and `rattle/rbsp` graduated: all 181 H.265 `stream_cases`
interpreter-vs-translation checks (adding the 110 missing streams from
`rattle2`), the four handwritten `kodecs-h265` boundary tests, and a workspace
Rust test harness that replays all 85 `rbsp::start_code::find` cases plus
100,000 random buffers across both SSE2 and AVX2.

Non-goals: changing `kodecs-h265`'s public API (tracked in
[#745](https://github.com/moq-dev/kodecs/issues/745)), exposing
`rbsp::start_code::find` from `kodecs-h265` or enabling `avx2 = true` on
`kodecs-h265`, copying stale `rattle2` oracle hashes verbatim, or adding a
`memchr` dependency.

## Plan

This follows the shadow-port retirement policy in
[rattle-port/README.md](/quest/m2/rattle-port/README.md) (the `kodecs_h265` and
`rbsp` shadow ports were already retired in
[kixel-ai/rattle2#604](https://github.com/kixel-ai/rattle2/pull/604), leaving
these unique vectors and tests to migrate into permanent suites here).

1. **Restore the 110 missing H.265 `stream_cases` inputs**:
   - Extract the 110 hex inputs that appear as `stream <hex> <answer> oracle`
     in `kixel-ai/rattle2@65bdc95e46fbc5c814e98677200a03c19e1af860:rattle/kodecs_h265/mir/cases.txt`
     (179 `stream` entries) and are absent from `rattle/kodecs_h265/mir/cases.txt`
     (currently 71 `stream_cases` entries: 69 from `rattle2` plus 2 added
     locally).
   - Add them to `rattle/kodecs_h265/mir/cases.txt` as `stream_cases` entries
     (bringing the total to 181) and run `just rattle-prove` on Linux to
     generate current-`main` interpreter answers and updated `mir/` records. Do
     not copy the old `rattle2` oracle hashes — they hash a different
     representation and predate intentional `main` fixes (such as
     [#767](https://github.com/moq-dev/kodecs/pull/767) PCM block-size bounds
     and [#769](https://github.com/moq-dev/kodecs/pull/769) PPS preservation
     across incompatible SPS updates); note any intentional divergences in the
     implementation PR.
   - Verify `translation_matches_the_interpreter` in
     `rattle/kodecs_h265/src/tests.rs` replays all 181 entries.

2. **Port the `kodecs-h265` boundary tests into `rattle/kodecs_h265/src/tests.rs`**:
   - Port `a_cut_changes_no_answer`, `any_sps_has_a_window`,
     `a_huge_slice_has_a_header`, and `a_long_header_is_read_whole` together
     with the minimal slice-header builder helpers (`PREFIX`, `escape`, `sets`,
     `header`, `header_of`, `unescape_whole`, `expected`) from
     `kixel-ai/rattle2@65bdc95e46fbc5c814e98677200a03c19e1af860:generated/kodecs_h265/tests/kodecs.rs`
     and `generated/kodecs_h265/tests/said/long.rs`.
   - Keep `long_slice_headers_are_read_whole` intact and verify non-overlapping
     coverage with `a_long_header_is_read_whole` (the existing test only varies
     extension length `240..=256` with `0xaa` bytes and no entry points or
     escapes, whereas `a_long_header_is_read_whole` covers up to 255 entry
     points, escaped zero runs, headers past 512 bytes, and forbidden `0 0 2`
     cuts inside the header).
   - Preserve `#[cfg_attr(miri, ignore = "it takes 256 MiB")]` on
     `a_huge_slice_has_a_header` and the Miri subsampling on
     `a_cut_changes_no_answer`.

3. **Add an unpublished Rust test harness for `rbsp::start_code::find`**:
   - Create a `publish = false` workspace crate `kodecs-rbsp-harness/`
     (registered in `Cargo.toml` `members` and `default-members`, with
     `kodecs-rbsp-harness.opt-level = 3` in `[profile.dev.package]` so the
     100,000-buffer test runs quickly, and listed in `README.md`'s
     testing-and-benchmarking-only members section, updating the count from
     five to six). Placing it outside `rattle/rbsp/` keeps
     `rattle/rbsp/mir/sources.sha256` untouched because `snek` hashes tracked
     files under `rattle/rbsp/`.
   - In `kodecs-rbsp-harness/build.rs`, invoke
     `python just/rattle.py emit rbsp <OUT_DIR>/generated` (emitting
     `cargo::rerun-if-changed` for `../rattle/rbsp`, `../snek.toml`, and
     `../just/rattle.py`) and include the generated `lib.rs` inside the
     harness crate.
   - Register `kodecs-rbsp-harness = ["rattle/rbsp/"]` in `quest.toml` under
     `[tests.clippy.unit_inputs]`, `[tests.test.unit_inputs]`, and
     `[tests.doctest.unit_inputs]` so selective `just ci` re-runs the harness
     whenever `rattle/rbsp/` changes, and teach `built_crates` in
     `just/rattle.py` that building `kodecs-rbsp-harness` requires `rbsp` (so a
     harness-only change still proves `rbsp` when its MIR is unpublished).
   - Replay all **85** deduplicated `start_code_cases` entries from
     `rattle/rbsp/mir/cases.txt` (note: `rattle/rbsp/cases.py` prints 88 lines
     with 3 duplicates) against `rattle/rbsp/src/cases.rt` across both SSE2
     (`allow_avx2(false)`) and AVX2 (`allow_avx2(true)`, when supported by the
     host CPU), asserting no other function has cases in
     `rattle/rbsp/mir/cases.txt`.
   - Port the 100,000 random-buffer differential test from
     `kixel-ai/rattle2@65bdc95e46fbc5c814e98677200a03c19e1af860:generated/rbsp/tests/reference.rs`,
     comparing translated `find` against
     `bytes.windows(3).position(|it| it == [0, 0, 1])` across both SSE2 and
     AVX2 (using `Box<[u8]>` per buffer without adding a `memchr` dependency).
   - Because `allow_avx2` is process-wide, serialize the SSE2/AVX2 toggles
     (either run both suites inside one `#[test]` or guard toggles with a
     `Mutex` as `kodecs-h264/src/decode/mc/vectors.rs:15-28` does, restoring
     `allow_avx2` after each toggle) so parallel test threads cannot flip each
     other's dispatch mode.

4. **Verify**:
   - Run `just rattle-prove` on Linux and commit the updated
     `rattle/kodecs_h265/mir/` records alongside the test changes.
   - Run `nix develop --command just ci` and confirm `rattle-check`,
     `rattle-package`, `lint`, `clippy`, `test`, and `doctest` all pass.

## Hosts

- linux - `just rattle-prove` and `just ci` run on Linux

## Closes

- [#771](https://github.com/moq-dev/kodecs/issues/771)

## Related

- [#745](https://github.com/moq-dev/kodecs/issues/745) - gives `kodecs-h265` API cleanup full 181-stream regression coverage before breaking changes
