# [XS] Ship license files in kodecs-mpegts and exclude proptest-regressions in kodecs-srt

## Goal

Ensure `kodecs-mpegts`'s published `.crate` tarball includes `LICENSE-APACHE`
and `LICENSE-MIT` (matching its declared `MIT OR Apache-2.0` license and
Apache-2.0 §4(a)) and exclude `proptest-regressions/` from `kodecs-srt`'s
published `.crate` tarball.

Non-goals: adding `deny.toml`, `cargo-deny` in `flake.nix`/`quest.toml`/Nightly,
or custom license-checking scripts in `just lint` (dropped as supply-chain
over-hardening for an 86-crate workspace already checked by `cargo shear` and
[audit-deps.md](/quest/m2/audit-deps.md)).

## Plan

Decided 2026-12-26 (pruned from PR #650):

- ✅ Fix only the two verified published-tarball defects (`kodecs-mpegts`
  missing license files and `kodecs-srt` shipping `proptest-regressions/`) and
  drop `deny.toml` / `cargo-deny` / Nightly advisory job / `just lint`
  ceremony (rejected: adding `pkgs.cargo-deny` to `flake.nix`, `[tests.deny]`
  to `quest.toml`, a new Nightly advisory job, and custom license-file lint
  parsing — churns every Nix dev shell and adds noisy transitive RustSec
  maintenance for a small audited workspace).

Steps:

1. Copy the root `LICENSE-APACHE` and `LICENSE-MIT` files into `kodecs-mpegts/`
   so `kodecs-mpegts`'s crates.io tarball includes both license texts.
2. Add `"proptest-regressions"` to `exclude` in `kodecs-srt/Cargo.toml`
   (`exclude = ["clippy.toml", "proptest-regressions"]`).
3. Verify `cargo package --locked --no-verify --list -p kodecs-mpegts -p kodecs-srt`
   confirms `LICENSE-APACHE` and `LICENSE-MIT` are packaged in `kodecs-mpegts`
   and `proptest-regressions/` is absent from `kodecs-srt`, and run
   `nix develop --command just ci`.
