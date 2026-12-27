# [S] Fix audit P2 hygiene in kodecs-rtmp, kodecs-v4l, kodecs-mpegts, and benchmark/CI scripts

## Goal

Close the verified P2 correctness, packaging, and reproducibility gaps surfaced
by the Dec 24–27 audit across `kodecs-rtmp`, `kodecs-v4l`, `kodecs-mpegts`,
`scripts/bench-*.sh`, `.github/inputs-cache.sh`, and
`.github/workflows/nightly.yml` in one small hygiene pass.

Non-goals: breaking public API changes, re-introducing `rand` or `rind` into
`kodecs-rtmp`, or re-recording `BENCHMARKS.md` unless verified cleanly on Linux.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation):

- ✅ Batch these low-risk P2 fixes into one small `m1` quest rather than
  dropping them or splitting into five tiny PRs.

Implementation steps:

1. **`kodecs-rtmp` handshake input cap, `DeterministicRng` lane mix, and `MIGRATE.md`**:
   - Enforce `MAX_INPUT_BYTES` (64 MiB) in `Io::read` while
     `self.handshake.is_some()` (`kodecs-rtmp/src/io.rs:102-116`) so greeting
     buffers honor `Io::read`'s documented memory bound before `poll_handshake`
     drains them.
   - Fix `DeterministicRng` (`kodecs-rtmp/src/handshake/mod.rs:74-103`) so its
     4 lanes actually mix across rotations (instead of evolving independently)
     and avoid an absorbing zero lane when a seed lane matches the XOR constant.
   - Add the omitted `0.6 -> 0.7` note in `kodecs-rtmp/MIGRATE.md` documenting
     the removal of Flash Player 9 HMAC handshakes from
     [#615](https://github.com/moq-dev/kodecs/pull/615).

2. **`kodecs-v4l` non-contiguous `NM12` explicit odd chroma stride**:
   - In `kodecs-v4l/src/m2m/layout.rs:113`, reject an explicit odd
     `format.planes[1].stride` for non-contiguous interleaved `NM12`
     (`(true, false)`), matching the contiguous `NV12` check landed in
     [#648](https://github.com/moq-dev/kodecs/pull/648), with a unit test.

3. **`kodecs-mpegts` tarball hygiene**:
   - Add `exclude = ["tests/proptest-regressions/"]` in
     `kodecs-mpegts/Cargo.toml` (matching `kodecs-srt/Cargo.toml:9` from
     [#671](https://github.com/moq-dev/kodecs/pull/671)) so proptest regression
     files are not shipped to crates.io.

4. **Benchmark scripts, Nightly C-reference filter, and `inputs-cache.sh`**:
   - Add `pkgs.brotli` to `devShells.bench` in `flake.nix:372` so
     `scripts/bench-size.sh:240-245` does not depend on ambient host packages,
     and add an explicit Linux OS guard in `just/nightly.just:50` /
     `scripts/bench-report.sh:19-24` (skipping `/proc/cpuinfo` when
     `BENCH_REPORT_SKIP_RUN=1` or failing clearly on non-Linux).
   - Add a lightweight compile check (or move out of raw bash heredocs if
     cleaner) so the 5 Rust size probes in `scripts/bench-size.sh:62-164` do
     not silently bitrot on API changes.
   - In `.github/workflows/nightly.yml:449-450`, include
     `kodecs-h264-reference/build.rs`, `kodecs-h264-reference/src/ffmpeg.rs`,
     `kodecs-h264-reference/src/openh264*`, `kodecs-h264-reference/benches/decode.rs`,
     and `kodecs-opus-harness/src/libopus.rs` in the C-reference benchmark
     change filter.
   - In `.github/inputs-cache.sh:23`, list the base commit's own `inputs/*.txt`
     files via `git ls-tree --name-only "$1" inputs/` (filtered to `*.txt`) and
     `git show "$1:$path"` for each, rather than hardcoding 4 filenames or
     globbing the working tree (which fails when a PR adds a new manifest file
     absent from `$1`). Pass the relevant crate argument to `fetch-tests` in
     `just/hw.just:27, 42` so GPU runners skip downloading Opus test vectors.

5. **Verification**:
   - Run `nix develop --command just ci`, `cargo package --list -p kodecs-mpegts`,
     and `actionlint`.
   - Attribute culprits with `quest pr caused-by`:
     [#597](https://github.com/moq-dev/kodecs/pull/597),
     [#622](https://github.com/moq-dev/kodecs/pull/622),
     [#615](https://github.com/moq-dev/kodecs/pull/615),
     [#648](https://github.com/moq-dev/kodecs/pull/648),
     [#613](https://github.com/moq-dev/kodecs/pull/613),
     [#640](https://github.com/moq-dev/kodecs/pull/640), and
     [#637](https://github.com/moq-dev/kodecs/pull/637) (severity `low`–`medium`).
