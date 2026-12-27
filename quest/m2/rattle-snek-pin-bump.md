# [S] Bump the shared snek pin to bwrap-free multi-arch snek-v0.2.0

## Goal

Adopt the released bwrap-free, multi-arch `snek-v0.2.0` toolchain (including
the `kixel-ai/rattle2` → `kixel-ai/snek` URL rename), remove the `x86_64`-only
proving gate and `bwrap`/AppArmor workarounds, and verify native Rattle proving
and offline packaging on both `aarch64-linux` (`azure-arm`) and `x86_64-linux`
CI containers.

Boundaries: removing `- x86_64` host bullets across `quest/` (done in
[#680](https://github.com/moq-dev/kodecs/pull/680)) and demoting this quest
from `## Required` to `## Related` across downstream Rattle quests (done in
[#686](https://github.com/moq-dev/kodecs/pull/686)) are already complete and
stay out of scope. Do not introduce throwaway Rattle crates or alter upstream
release packaging.

## Plan

- **Pin `snek-v0.2.0` and migrate upstream URLs**:
  - Update `snek.toml`: bump `[upstream.snek].pins` from `snek-v0.1.0` to
    `snek-v0.2.0`, update `[rattle]` (`commit`, `compiler`) and
    `[rattle.stdlib]` (`release`, `sha256`), and migrate `kixel-ai/rattle2` →
    `kixel-ai/snek` in `[upstream.snek].url` and `[rattle.stdlib].repository`
    per upstream [kixel-ai/rattle2#532](https://github.com/kixel-ai/rattle2/pull/532).
    Also update the `kixel-ai/rattle2` entry under `# Upstreams & Downstreams`
    in `AGENTS.md` to `kixel-ai/snek`.
  - Add `nix/snek-v0.2.0.json` with all four platform checksums
    (`aarch64-darwin`, `aarch64-linux`, `x86_64-linux`, `x86_64-windows`) from
    the release `SHA256SUMS` and retire `nix/snek-v0.1.0.json`. There is no
    `rattle2` flake input: `flake.nix` reads `snek.toml` and `nix/<tag>.json`
    to fetch standalone `snek-${system}.tar.gz` release tarballs, and
    `.github/workflows/nightly.yml` reads the same files for Windows.
- **Widen Linux proving to `x86_64` and `aarch64`**:
  - Update `prover` in `just/rattle.py` from `("Linux", "x86_64")` to accept
    both `("Linux", "x86_64")` and `("Linux", "aarch64")`, and update its
    non-prover error message accordingly.
  - Update `just/rattle.just` docstrings, the Rattle section of `AGENTS.md`,
    and remaining `"x86-64 Linux"` proving instructions in `quest/` (such as
    `quest/m2/kodecs-aac/`, `quest/m2/kodecs-rtsp/`, `quest/m2/kodecs-aec/`,
    and `quest/m2/unify-video-poc-and-au-framing-in-codec-crates.md`) to
    reflect dual-arch Linux proving (`x86_64` and `aarch64`, including
    `azure-arm`) rather than `x86-64 Linux` only.
- **Drop `bwrap` and AppArmor workarounds**:
  - Remove `pkgs.bubblewrap` (and its sandbox comment) from `snek-tools` in
    `flake.nix` once `snek-v0.2.0` is bwrap-free.
  - Remove the `Enable the proof sandbox` step
    (`sudo sysctl -w kernel.apparmor_restrict_unprivileged_userns=0`) from
    `.github/workflows/release.yml`.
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

## Waiting

- kixel-ai/rattle2: wait for the bwrap-free, multi-arch `snek-v0.2.0` release
  to ship (per the maintainer's 2026-12-26 decision in
  [#679](https://github.com/moq-dev/kodecs/issues/679), upstream is bundling
  bwrap removal, native `aarch64-linux` proving, and the repo rename into
  `snek-v0.2.0` with no separate `snek-v0.1.1` release). Upstream chain:
  [#510](https://github.com/kixel-ai/rattle2/pull/510),
  [#521](https://github.com/kixel-ai/rattle2/pull/521), and
  [#532](https://github.com/kixel-ai/rattle2/pull/532) are merged;
  [#507](https://github.com/kixel-ai/rattle2/issues/507) and
  [#525](https://github.com/kixel-ai/rattle2/pull/525) (drop `bwrap`) remain
  open ahead of `quest/m19/snek-multi-arch-proving.md`,
  `quest/m19/rename-rattle2-to-snek.md`, and
  `quest/m19/release-snek-v0-2-0.md`. Verify cleared by checking that the
  `snek-v0.2.0` release (on `kixel-ai/snek` once renamed, or `kixel-ai/rattle2`
  if redirected) publishes `SHA256SUMS` for all four platforms and matching
  precompiled `stdlib` on `https://mir.moq.dev`.
