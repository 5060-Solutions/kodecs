# [S] Wire shared Rattle workspace plumbing

## Goal

Wire the pinned `snek-v0.1.0` toolchain and shared Rattle build, proof, MIR,
packaging, release, and documentation plumbing into this repository so future
Rattle crates can land without duplicating CI or release machinery. This quest
adds no `.rt` crates and is ready today because `just ci` remains green on
`azure-x64` and `desktop` when no `.rt` crates exist.

## Plan

Decided 2026-12-26 (maintainer, `/quest-plan`): split the shared plumbing out
of PR #642 (`kodecs-h265-rattle`) and generalize it for every future Rattle
crate. The H.265 graduation can rebase and trim its duplicated plumbing once
this quest lands.

- Add the `snek-v0.1.0` pin and shared Rattle entry points to `flake.nix`,
  `just/rattle.just`, `just/nightly.just`, `quest.toml`,
  `.github/workflows/release.yml`, and `AGENTS.md` without adding an `.rt`
  crate. A zero-crate workspace must not invoke `bwrap`.
- Discover every crate below `rattle/` dynamically in `just/rattle.just` and
  `just/nightly.just`. Do not hardcode `kodecs_h265`. The same discovery must
  include `.rt` modules and `snek.toml` files kept inside a published
  `kodecs-*` crate, because in-crate ports such as the shared H.264 DPB use that
  layout.
- Use generalized `rattle/**` path triggers in `quest.toml`, together with the
  in-crate `.rt` and `snek.toml` paths, so future Rattle crates select the right
  checks without another quest edit.
- Run a separate unprivileged `verify-rattle-package` job before `release` in
  `.github/workflows/release.yml`. It has `contents: read` only, no `publish`
  or `mir-write` environment, and runs package verification before the
  OIDC-privileged release job.
- Keep the MIR flow read-only on PR and merge-queue jobs in
  `.github/workflows/queue-build.yml` and `.github/workflows/nightly.yml`.
  Fetch an existing artifact over HTTPS, and when a changed `.rt` module has no
  remote MIR yet, build and check it locally instead of failing the queue.
  Only protected `main` release jobs get `mir-write`, upload the generated MIR,
  and verify the artifact before publishing. Include the cache wiring in
  `.github/workflows/nix-cache.yml` so non-proving hosts can copy a verified
  MIR cache rather than invoke `bwrap`.
- Move `concurrency` from workflow scope to the `release` job so create-only
  MIR uploads are not cancelled by a newer push, and give the `mir` job an
  explicit timeout.
- Document `.rt` proving and the MIR-cache copy workaround for non-proving
  hosts in `AGENTS.md`.

Name the `snek.toml` pin and its target matrix in the shared configuration so
future pin bumps have one source of truth.

The shared proof boundary is native Rattle with `#![total]` and
`#![never_panics]` `.rt` cores and thin Rust shells. Published packages
materialize plain `.rs` sources and build offline without `snek`.

## Hosts

- linux - `just ci` and the shared Rattle packaging checks run here. Native
  ARM64 proving is landing in [kixel-ai/rattle2#510](https://github.com/kixel-ai/rattle2/issues/510)
  via `quest/m19/snek-multi-arch-proving.md`, after
  which `azure-arm` joins `x86_64` as a peer proving host.
