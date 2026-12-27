# [S] Adopt snek-v0.2.0 for multi-arch proving, per-host pins, and 1.91 MSRV

## Goal

The interim `snek-v0.1.1` pin provides bwrap-free x86-64 proving, and
`pkgs.bubblewrap` has been removed from `flake.nix`. Complete the `snek-v0.2.0`
pin bump by adding native `aarch64-linux` proving, migrating `snek.toml` and
`just/rattle.py` to per-host `[rattle.hosts.<arch>]` pins and
`snek toolchain --can-prove`, and verifying Rust 1.91 MSRV and clean `clippy`
lints on generated Rust — closing
[#679](https://github.com/moq-dev/kodecs/issues/679),
[#718](https://github.com/moq-dev/kodecs/issues/718), and
[#721](https://github.com/moq-dev/kodecs/issues/721).

Adopt the multi-arch `snek-v0.2.0` toolchain and verify native Rattle proving
and offline packaging on both `aarch64-linux` (`azure-arm`) and `x86_64-linux`
CI containers.

Boundaries: removing `- x86_64` host bullets across `quest/` (done in
[#680](https://github.com/moq-dev/kodecs/pull/680)) and demoting this quest
from `## Required` to `## Related` across downstream Rattle quests (done in
[#686](https://github.com/moq-dev/kodecs/pull/686)) are already complete and
stay out of scope. Migrating `kixel-ai/rattle2` → `kixel-ai/snek` URLs is also
out of scope here because upstream
[release-snek-v0-2-0.md](https://github.com/kixel-ai/rattle2/blob/main/quest/m19/release-snek-v0-2-0.md)
deferred `rename-rattle2-to-snek.md` until after `snek-v0.2.0`. Do not
introduce throwaway Rattle crates or alter upstream release packaging.

## Plan

- **Pin `snek-v0.2.0` with per-host `[rattle.hosts.<arch>]` tables**:
  - Update `snek.toml`: bump `[upstream.snek].pins` from `snek-v0.1.1` to
    `snek-v0.2.0` (keeping `url = "https://github.com/kixel-ai/rattle2"`), and
    migrate `[rattle]` (`compiler`) and `[rattle.stdlib]` (`repository`,
    `release`, `sha256`) to `[rattle]` (`commit`) plus
    `[rattle.hosts.x86_64-linux]` and `[rattle.hosts.aarch64-linux]`
    (`compiler`, `stdlib`) per upstream
    [kixel-ai/rattle2#561](https://github.com/kixel-ai/rattle2/pull/561). Keep
    explicit `[rattle.hosts.<arch>]` tables rather than omitting `[rattle]` so
    compiler and stdlib digests remain explicit and auditable in git diffs
    (matching `AGENTS.md`).
  - Add `nix/snek-v0.2.0.json` with all four platform checksums
    (`aarch64-darwin`, `aarch64-linux`, `x86_64-linux`, `x86_64-windows`) from
    the release `SHA256SUMS` and retire `nix/snek-v0.1.1.json`. There is no
    `rattle2` flake input: `flake.nix` and `.github/workflows/nightly.yml` only
    read `[upstream.snek]` and `nix/<tag>.json` to fetch standalone
    `snek-${system}.tar.gz` release tarballs.
- **Widen Linux proving via `snek toolchain --can-prove`**:
  - Replace the hardcoded `(platform.system(), platform.machine()) == ("Linux", "x86_64")`
    check for `prover` in `just/rattle.py` with querying
    `snek toolchain --can-prove` (exit 0 on proving hosts), and update its
    non-prover error message accordingly.
  - Update `just/rattle.just` docstrings, the Rattle section of `AGENTS.md`,
    and remaining `"x86-64 Linux"` proving instructions in `quest/` (such as
    `quest/m2/kodecs-aac/`, `quest/m2/kodecs-rtsp/`, and `quest/m2/kodecs-aec/`)
    to reflect dual-arch Linux proving (`x86_64` and `aarch64`, including
    `azure-arm`) rather than `x86-64 Linux` only.
- **Update multi-host `mir/sources.sha256` records**:
  - Run `just rattle-prove` (`snek prove --write`) on any in-tree Rattle crates
    landed by then so every `mir/sources.sha256` updates to the multi-host
    format, and verify `x86_64-linux` and `aarch64-linux` produce
    byte-identical `mir/sources.sha256`.
- **Verify Rust 1.91 MSRV and clean clippy lints (`#718`)**:
  - Upstream [kixel-ai/rattle2#566](https://github.com/kixel-ai/rattle2/issues/566)
    was fixed by merged PR
    [kixel-ai/rattle2#576](https://github.com/kixel-ai/rattle2/pull/576)
    ("Write Rust that a 1.91 crate can lint without declaring our cfgs"),
    replacing `u128::isolate_lowest_one` (Rust 1.97+) with Rust 1.91-compatible
    code and removing undeclared `cfg(mir2rs_scalar)` warnings.
  - Once `snek-v0.2.0` is pinned, verify `just ci` and `just rattle-package`
    pass `clippy::incompatible_msrv` (against `rust-version = "1.91"`) and
    `unexpected_cfgs` on a real `.rt` crate without lint suppressions, and
    remove `"cfg(mir2rs_scalar)"` from root `Cargo.toml`'s
    `[workspace.lints.rust] unexpected_cfgs.check-cfg` if present and no longer
    emitted by `snek-v0.2.0`.
- **Verify runtime proving and offline packaging**:
  - Exercise a real `.rt` crate — using an in-tree Rattle crate if one has
    landed on `main` by then, or an uncommitted overlay / open graduation
    branch (such as [#642](https://github.com/moq-dev/kodecs/pull/642))
    without committing a throwaway crate — on both `aarch64-linux`
    (`azure-arm`) and `x86_64-linux` (including self-hosted `public` CI
    containers):
    - Run `just mir` (`mir-check`) so `snek prove --check` actually executes
      the prover on both architectures rather than short-circuiting on a cached
      HTTPS fetch.
    - Verify precompiled `stdlib` fetch from `https://mir.moq.dev` and
      `just rattle-check` on the cache/fetch path.
    - Confirm a deliberate failing proof fails loudly under `just rattle-prove`
      (or `just mir`).
    - Run `just rattle-package` to verify offline crates.io archive
      materialization and tests without `snek` on `PATH`.
- **CI and cache impact**:
  - `snek.toml`, `nix/`, `flake.nix`, and `just/rattle.py` sit in
    `quest.toml`'s `invalidate_all` and `shell` lists, so this change selects
    the full `just ci` gate and refreshes cached Nix shells via
    `.github/workflows/nix-cache.yml`.

## Hosts

- linux - run native Rattle proving and offline packaging checks on both
  `aarch64-linux` (`azure-arm`) and `x86_64-linux`.

## Closes

- [#679](https://github.com/moq-dev/kodecs/issues/679)
- [#718](https://github.com/moq-dev/kodecs/issues/718)
- [#721](https://github.com/moq-dev/kodecs/issues/721)

## Waiting

- kixel-ai/rattle2: wait for the bwrap-free, multi-arch `snek-v0.2.0` release
  to ship. The `snek-v0.1.1` pin already covers bwrap removal and x86-64
  proving, and [kixel-ai/rattle2#576](https://github.com/kixel-ai/rattle2/pull/576)
  (Rust 1.91 MSRV and `cfg(mir2rs_scalar)` fixes for
  [#718](https://github.com/moq-dev/kodecs/issues/718)) is already merged on
  `main`. The remaining upstream work is native `aarch64-linux` proving,
  per-host `[rattle.hosts.<arch>]` pins, and `snek toolchain --can-prove`
  ([kixel-ai/rattle2#561](https://github.com/kixel-ai/rattle2/pull/561),
  implementing
  [snek-multi-arch-proving](https://github.com/kixel-ai/rattle2/blob/main/quest/m19/snek-multi-arch-proving.md))
  and cutting
  [release-snek-v0-2-0](https://github.com/kixel-ai/rattle2/blob/main/quest/m19/release-snek-v0-2-0.md)
  (the `kixel-ai/rattle2` → `kixel-ai/snek` rename is deferred until after
  `snek-v0.2.0`). Verify readiness by checking that `snek-v0.2.0` publishes
  `SHA256SUMS` for all four platforms and matching precompiled `stdlib` bundles
  on `https://mir.moq.dev`.
