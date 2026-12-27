# [M] Fix Rattle workspace plumbing (#682), Miri cache soundness, and release/lint gates

## Goal

Fix the blocking defects in unreleased shared Rattle plumbing
([#682](https://github.com/moq-dev/kodecs/pull/682)) and existing `quest.toml` /
`just` / workflow gates before the first Rattle crate graduates:
1. Decouple `[tests.rattle]` from forcing `snek prove --check` on non-Rattle
   PRs, busting global public task caches, and expanding `.rt` edits to all
   workspace crates.
2. Pull forward `rattle/` support in `just lint` (`llms.txt` relative paths and
   doc-example checks) and `rattle/*` fuzz target discovery (currently carried
   inside [#642](https://github.com/moq-dev/kodecs/pull/642)) so all open Rattle
   PRs share one clean base.
3. Fix `just/rattle.py` edge-case bugs, gate `just rattle-package` pre-merge on
   Rattle changes, fix `.github/workflows/release.yml`'s out-of-order
   `release-pr` race, missing timeouts, and zero-crate runner overhead, and fix
   `nightly.yml`'s hosted `ubuntu-latest` AppArmor gap.
4. Close `quest.toml`'s public task-cache holes on `miri-vaapi` / `miri-nvenc`
   and `exclude_units` blacklist drift, and fix `just/gate.just`'s workflow
   watcher regex.

Non-goals: bumping `snek` to `v0.2.0`
([rattle-snek-pin-bump.md](/quest/m2/rattle-snek-pin-bump.md)), reversing
[#686](https://github.com/moq-dev/kodecs/pull/686)'s `## Related` link on
`rattle-snek-pin-bump.md`, adding a new uncached merge-queue gate for manual
`Cargo.toml` version bumps (rely on `#682`'s `release_always = false` plus
review), or landing any `.rt` codec crate here.

## Plan

Decided 2026-12-27 (maintainer, `/quest-plan` Dec 24–27 audit remediation and
review round 1):

- ✅ Pull `#642`'s `just lint` (`llms.txt` relative manifest paths and
  `rattle/*/src/` doc-example lint) and `rattle/*` fuzz discovery fixes forward
  into this shared plumbing quest so `#642` and `#687`–`#697` do not conflict,
  and keep `#686`'s `## Related` link on `rattle-snek-pin-bump.md` so open
  Rattle PRs remain authorable while `snek-v0.2.0` finishes upstream.
  - Rejected: reversing `#686` to re-gate all Rattle quests on
    `rattle-snek-pin-bump.md`.
  - Rejected: leaving `llms.txt` and fuzz discovery fixes inside `#642`.
- ✅ Do not add a manual `Cargo.toml` version-bump gate; `#682` already set
  `release_always = false` (closing `#636`'s direct crates.io publish hazard),
  and a branch/base-dependent check cannot live in cached `just lint` and would
  require fragile merge-queue heuristics on `quest-queue/main/candidate`.
  - Rejected: adding a separate `cache = false` merge-queue task to reject
    `Cargo.toml` version bumps outside release PRs.

Implementation steps:

1. **Decouple `[tests.rattle]` from non-Rattle PRs, diff-scoping, and public cache keys**:
   - Audit `quest.toml:42-55, 66, 82, 111, 132, 152, 184, 199` and
     `just/rattle.py:166-184`: today `after = ["rattle"]` on all 5 Cargo tasks
     plus `miri-vaapi` and `miri-nvenc` causes Quest to (a) run `[tests.rattle]`
     on every Rust PR — falling through to `snek toolchain` + `snek prove --check`
     the moment any proof-only library without `[rs]` (`rattle/rbsp`) lands,
     (b) expand any single `.rt` edit to `reachedWhole` across every workspace
     crate, and (c) fold the global Rattle paths digest into every downstream
     task's public cache key.
   - Separate **proof verification** (path-scoped `[tests.rattle]`, no downstream
     `after` on unrelated crates) from **MIR hydration** before Cargo builds
     (or run lightweight fetch-only hydration when a built crate actually
     depends on Rattle MIR, with `rattle.py` never invoking `snek prove` on a
     hydrate-only path). Verify with `quest test --tier gate --all --explain-key`
     and `quest test --tier gate --base ... --json` on a simulated `.rt` edit
     and a simulated `kodecs-opus` edit that:
     - Editing `kodecs-opus` never triggers `snek prove` and preserves public
       cache keys across Rattle edits.
     - Editing an isolated `.rt` crate only tests crates that depend on it.

2. **Fix `just/rattle.py` edge cases and gate `just rattle-package` pre-merge**:
   - In `just/rattle.py:106-114`, resolve `Path(p["manifest_path"]).parent.resolve()`
     so symlinked checkouts never hit `KeyError`, and do not crash on
     `publish = false` workspace crates that declare `[rs]` (skip non-publishable
     crates or validate explicitly).
   - In `just/rattle.py:92, 129`, walk `generated.rglob("*")` (files only) and
     emit a clean `sys.exit(...)` when an expected file is absent from the
     unpacked `.crate` archive instead of raising `IsADirectoryError` or raw
     `FileNotFoundError`.
   - In `just/rattle.py:141`, remove only the `snek` binary (e.g., via a wrapper
     or filtered temp bin dir / shim check) instead of stripping the entire
     `PATH` directory containing `snek` (which drops `cargo`/`cc` outside Nix).
   - In `just/rattle.py:171`, detect unpublished-MIR 404 robustly without relying
     solely on exact trailing stderr suffix matching.
   - Gate `just rattle-package` pre-merge by running it **inside `[tests.rattle]`
     immediately after `rattle-check`** (so unpublished `.rt` digests have
     already been proved into the local cache rather than failing with 404),
     and materialize `src/generated/` inside a **temporary workspace copy**
     instead of mutating the shared checkout where concurrent Cargo tasks may
     be compiling.

3. **Pull forward `rattle/` lint and fuzz discovery (`just/gate.just`, `.github/fuzz-targets.sh`, `just/fuzz.just`, `.github/workflows/fuzz.yml`)**:
   - Update `just/gate.just:117` to scan `rattle/*/src/` alongside `kodecs-*/`
     for ```` ```ignore ```` doc examples, and update `just/gate.just:170-180`
     to derive each published crate's workspace-relative manifest directory from
     `cargo metadata` instead of hardcoding `$name/README.md` (which is
     impossible for `rattle/kodecs_aac/`).
   - Update `.github/fuzz-targets.sh`, `just/fuzz.just`, and
     `.github/workflows/fuzz.yml` to discover and cache fuzz targets under
     `rattle/*/fuzz/` alongside `*/fuzz/`.

4. **Fix `.github/workflows/release.yml`, `just/nightly.just`, and `.github/workflows/nightly.yml`**:
   - In `just/nightly.just:172-183`, prevent an overtaking non-release push from
     running `release-plz release-pr` while an earlier merged release commit
     has not yet published to crates.io under `release_always = false` (`release`
     is already serialized at `release.yml:63-65`, so the race happens when
     earlier `mir` / `verify-rattle-package` jobs finish out of order): skip
     `release-plz release-pr` when any **publishable crate without
     `release = false` in `.release-plz.toml`** has a `Cargo.toml` version
     ahead of its latest `<package>-v<version>` tag (excluding `publish = false`
     harnesses at `0.0.0` and new crates awaiting first manual publish).
   - Add `timeout-minutes: 30` to `verify-rattle-package` and `release` in
     `.github/workflows/release.yml:46, 57`. To skip booting two Nix runners on
     zero-Rattle pushes without using invalid job-level `hashFiles(...)`, add a
     small checkout-only `detect` job that outputs `has_rattle` (checking for
     `rattle/**/snek.toml` or `kodecs-*/**/snek.toml`), gate `mir` and
     `verify-rattle-package` on `needs.detect.outputs.has_rattle == 'true'`,
     and **repeat the full repository/branch/public/non-deleted guard**
     (`github.repository == 'moq-dev/kodecs' && github.ref == 'refs/heads/main' && !github.event.repository.private && !github.event.deleted`)
     on `detect`, `mir`, `verify-rattle-package`, and `release` alongside any
     `always()` / `skipped` result check so forks can never trigger `release`.
   - In `.github/workflows/nightly.yml:266-288`, enable unprivileged userns when
     the `gate` job runs on hosted `ubuntu-latest` (matching `release.yml:31-33`)
     until `snek-v0.2.0` removes `bwrap`.

5. **Close `quest.toml` Miri cache & `exclude_units` holes and fix watcher lint**:
   - In `quest.toml:183-204`, close the public task-cache soundness holes on
     `miri-vaapi` and `miri-nvenc` (either set `cache = false` or list their
     compiled workspace dependencies — `kodecs-h264`, `kodecs-h265`,
     `kodecs-h264-harness`, `inputs/h264-*.txt` — in `inputs` so codec edits
     cannot hit stale public Miri passes). Remove redundant `"Cargo.toml", "Cargo.lock"`
     from `miri-vaapi`'s `inputs`.
   - Replace or lint-guard the fragile hardcoded `exclude_units` blacklists in
     `quest.toml:80-103` (`clippy-reference`) and `quest.toml:130-149`
     (`test-host`) so adding a new workspace crate (`kodecs-aac`, `kodecs-mp4`,
     etc.) cannot accidentally pull it into `.#reference-build` or churn
     `test-host`'s cache key.
   - Fix `just/gate.just:129`'s workflow watcher regex to handle workflow names
     containing spaces.

6. **Verification**:
   - Test with both the empty workspace and a disposable local fixture carrying
     a proof-only `rattle/rbsp` + publishable `rattle/kodecs_h265` (without
     committing a throwaway crate), verify `quest test --tier gate --explain-key`
     and `actionlint`, and run `nix develop --command just ci`.
   - Attribute culprits with `quest pr caused-by`:
     [#682](https://github.com/moq-dev/kodecs/pull/682) (unreleased, severity
     `medium`) and [#625](https://github.com/moq-dev/kodecs/pull/625) /
     [#619](https://github.com/moq-dev/kodecs/pull/619) (Miri cache keys,
     severity `medium`).

## Hosts

- linux - verify `quest test` cache keys, `rattle-package`, `actionlint`, and `just ci`.

## Related

- [Bump the shared snek pin to bwrap-free multi-arch snek-v0.2.0](/quest/m2/rattle-snek-pin-bump.md) - remains `Related` per [#686](https://github.com/moq-dev/kodecs/pull/686) and removes `bwrap`/AppArmor once upstream releases
- [Graduate kodecs-h265 and rbsp from rattle2 as native Rattle](/quest/m2/kodecs-h265-rattle.md) - can drop its duplicate `just/gate.just` and fuzz-discovery patches once this lands
