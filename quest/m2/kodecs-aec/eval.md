# [S] Wire kodecs-aec pipeline, run AECMOS-48k & moq evaluation, and prepare publish

## Goal

`kodecs-aec` wires the full front-end pipeline (resampler, AEC3, NS, AGC2,
soft-knee limiter, and live telemetry), passes automated synthetic-RIR +
AECMOS-48k verification and `wasm32 +simd128` budget benchmarks, passes an
uncommitted `[patch.crates-io]` evaluation in `moq-dev/moq` (`rs/moq-audio` and
browser `AudioWorklet`), and pauses for a maintainer keep/revise/drop verdict
before publishing to crates.io.

Non-goals: landing the uncommitted `[patch.crates-io]` override in
`moq-dev/moq`; publishing `kodecs-aec` to crates.io without an explicit
maintainer keep verdict.

## Plan

1. **Full pipeline wiring & verification harness**:
   - Wire the top-level `kodecs-aec` processor chaining render-reference analysis,
     capture high-pass filtering, sub-band splitting, AEC3, NS, band synthesis,
     full-band AGC2, and soft-knee limiting (matching `sonora 0.3.0`'s stage
     order) with configurable stage toggles, zero per-quantum heap allocations,
     and unified live telemetry (`erle_db`, `delay_ms`, `echo_return_loss_db`,
     `saturated`).
   - Add offline `just ci`-gated synthetic-RIR tests in `kodecs-aec-harness`
     measuring single-talk ERLE, double-talk near-end SNR and spectral
     distortion (catching fake-ERLE duckers that suppress near-end speech),
     non-linear speaker distortion, stereo capture/render, and delay jumps /
     clock skew across `host`, `asan`, `wasm32 +simd128`, and `simd` with zero
     external runtime or network dependencies.
   - Gate the interpreter parity cases (`kodecs-aec/mir/cases.txt`) on an executed
     `wasm32` build, scalar and `+simd128`. Until then the gate only compiles
     both, and each kernel PR runs them by hand. Keep the WebAssembly runtime out
     of the default dev shell (Wasmer adds 325 MiB to every host and CI runner).
   - Run non-intrusive AECMOS-48k scoring (external ONNX/Python scorer as used
     in `moq-dev/bench`) as a manual evaluation step rather than an offline
     `just ci` gate, recording the AECMOS-48k scores alongside the `moq`
     evaluation report.
   - Benchmark standalone `wasm32-unknown-unknown +simd128` size and latency
     against the 2026-12-25 `sonora 0.3.0` reference spike baseline
     (`101.5 KiB` brotli, `0.476 ms` per 10 ms quantum) via `swole bench -p
     kodecs-aec` and a `wasm32` size/speed script.
2. **Cold-start docs, examples, and crates.io metadata**:
   - Add crate-level `//!` rustdoc in `kodecs-aec/src/lib.rs` (documenting what
     Rattle proves about MIR versus what the synthetic-RIR / AECMOS-48k harness
     verifies, plus the isolated `mir2rs` runtime boundary), plain one-line
     docs on every public export, and
     `#[cfg(doctest)] #[doc = include_str!("../README.md")] struct ReadmeDoctests;`
     with zero `ignore` blocks.
   - Write `kodecs-aec/README.md`, add a self-contained runnable example under
     `kodecs-aec/examples/` exercising render/capture AEC3 + NS + AGC2 +
     limiting and telemetry readout, verify `kodecs-aec/Cargo.toml` sets
     `license = "BSD-3-Clause"` with `kodecs-aec/LICENSE` plus crates.io
     metadata (`readme`, `keywords`, `categories`, `authors`, `exclude`), and
     verify offline `cargo package`, `RUSTDOCFLAGS="-D warnings" cargo doc`,
     and `nix develop --command just ci`.
3. **Downstream `[patch.crates-io]` evaluation in `moq-dev/moq`**:
   - From the draft PR, test `kodecs-aec` against `moq-dev/moq` using an
     uncommitted local `[patch.crates-io]` / path override:
     - Replace `sonora` in `rs/moq-audio` with `kodecs-aec` (including the
       soft-knee limiter replacing hard `clamp(-1.0, 1.0)` clipping), verifying
       `moq-audio` tests and native CPU/ERLE/AECMOS parity.
     - Evaluate the `wasm32-unknown-unknown +simd128` `AudioWorklet` build
       alongside `kodecs-opus` (against the 2026-12-25 combined budget baseline
       of `233.7 KiB` brotli and `2.507 ms` per 20 ms frame) as the replacement
       for `moq-dev/moq`'s `quest/0.24/browser-wasm-aec.md` `sonora` wrapper.
   - Report the `moq` diff, ERLE/AECMOS scores, WASM bundle sizes, and quantum
     timings in the draft PR, then pause under PR `## Waiting` for a
     `Maintainer:` keep/revise/drop verdict before merging or publishing.
4. **On a keep verdict**:
   - Land with `release = false` still set in `.release-plz.toml`, then follow
     `.release-plz.toml`'s first-release procedure (manual first publish,
     `kodecs-aec-v<version>` tag, Trusted Publishing setup, then remove
     `release = false` and add `kodecs-aec` to root `README.md` and `llms.txt`).
   - On a drop verdict, stop before publishing, remove `kodecs-aec` and
     `kodecs-aec-harness` (along with their fuzz targets and root `Cargo.toml`,
     `.release-plz.toml`, and `just clippy` entries so no unused crate remains
     on `main`), and report the findings.

- **Evaluation report (completed 2026-12-28 on the Linux ARM64 host):**

  The quest remains open while the maintainer chooses Keep, Revise, or Drop.

  - `quest gate nix develop --command just ci` passed. The affected gate ran lint,
    Rattle checks, clippy, 62 harness tests, 4 crate tests, scalar MIR parity, and
    doctests.
  - `quest gate nix develop --command just rattle-package` passed. The materialized
    archive built offline and ran its four tests, including the available AVX2
    parity path.
  - `RUSTDOCFLAGS="-D warnings" cargo doc -p kodecs-aec --no-deps --locked` passed.
  - The runnable pipeline example completed successfully.
  - A synthetic 20-second 48 kHz render, microphone, and enhanced recording scored
    `aecmos_echo=4.346` and `aecmos_deg=3.687` with the Microsoft AECMOS-48k model.
    Final telemetry was ERLE `9.57 dB`, delay `20.0 ms`, ERL `4.93 dB`, and no
    saturation. The model SHA256 was
    `b57bc007046d7230008ad2b802cb378f998ff3d96be074389a4d07533b7d4aaf`.
  - The native benchmark measured `262.3 us` for a stereo 48 kHz quantum,
    `107.3 us` with a muted microphone, `107.2 us` after silence, and `7.411 us`
    for a 48-to-16-to-48 resample quantum.
  - Scalar and `+simd128` `wasm32-unknown-unknown` checks passed. An optimized
    standalone pipeline probe measured 54,302 bytes scalar and 48,770 bytes with
    `+simd128` after Brotli, and `0.382 ms` and `0.142 ms` per 10 ms mono quantum.
    The reference spike was 101.5 KiB and 0.476 ms.
  - The committed `kodecs-aec-harness/wasm-bench.sh` reproduces the standalone
    probe in the bench shell. It measured 41,140 bytes scalar and 36,006 bytes
    with `+simd128` after Brotli, and 0.396 ms and 0.184 ms per 10 ms mono
    quantum for its fixed 2,000-quantum workload. The script times the same
    `wasm-opt -Oz` artifact whose size it reports.
  - An evaluation-only `[patch.crates-io]` in a temporary `moq-dev/moq` worktree
    replaced `sonora` in `moq-audio` with `kodecs-aec` and passed all 339 active
    `moq-audio` library tests. The temporary worktree and patch were removed. The
    checked-out `moq` revision has no browser AEC wrapper, so browser evaluation is
    limited to the standalone WASM probe. No live hardware recording was available
    on this host.

  The direct Git-checkout `cargo package --offline` command cannot run before the
  Rattle-generated `src/generated` sources are materialized. `just rattle-package`
  materializes those sources, verifies the archive, and passed offline.

  A same-input side-by-side run was also made with `sonora 0.3.0`, configured for
  mono 48 kHz, a 20 ms stream delay, and explicit AEC3, high-pass, noise
  suppression, and AGC2 stages. The AECMOS-48k grader scored the rerun
  `kodecs-aec` output at `aecmos_echo=3.717` and `aecmos_deg=2.502`, versus
  `sonora` at `4.538` and `2.182`, using the model SHA256 recorded above. A Swole
  wall-clock probe on the same ARM64 host measured `51.79 us` for a mono
  `kodecs-aec` quantum and `95.29 us` for the corresponding fully enabled
  `sonora` quantum. Swole could not report allocation counts on this host. These
  are standalone processor measurements, not the missing downstream adapter
  comparison.

  The required combined `kodecs-aec` plus `kodecs-opus` AudioWorklet bundle was
  not run because the checked-out `moq-dev/moq` revision has no browser AEC
  wrapper. The 233.7 KiB / 2.507 ms combined reference therefore remains
  unverified, and the standalone numbers above must not be read as that result.

## Hosts

- linux - `just ci`, `kodecs-aec-harness`, and `wasm32` evaluation run on Linux

## Closes

- [#582](https://github.com/moq-dev/kodecs/issues/582)

## Related

- [#556](https://github.com/moq-dev/kodecs/issues/556) - sibling native-Rattle `kodecs-aac` audio codec

## Waiting

- Maintainer: choose Keep, Revise, or Drop before any release or downstream
  landing. Keep is recommended for the native crate because its verification,
  package, and standalone WASM checks passed, with an explicit AECMOS tradeoff.
  With all four Sonora stages enabled, `kodecs-aec` scored `3.717` echo and
  `2.502` degradation versus Sonora's `4.538` and `2.182`. Echo parity was not
  met, while degradation was `0.320` MOS higher. The native mono quantum
  measured `51.79 us` for `kodecs-aec` versus `95.29 us` for Sonora on this
  host, so Keep accepts lower residual-echo quality in exchange for the native
  CPU result and crate readiness. The browser replacement still needs its
  downstream AudioWorklet adapter and combined `kodecs-opus` budget check.
  Revise would require that adapter and check before browser adoption. Drop
  would remove the crate and its harness.
