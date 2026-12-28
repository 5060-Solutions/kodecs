kodecs is a Cargo workspace of media crates that are useful without MoQ; moq-dev/moq depends on them by crates.io version. See `README.md` for the crates.

# Commands

Run recipes inside the Nix dev shell. Before pushing, run `nix develop --command just ci` for lint, format, compilation, tests, and Verus proofs (Linux only). Like the merge queue, it checks crates changed since the merge base with `origin/main` and their dependents. Changes to `flake.nix`, `flake.lock`, or files in `quest.toml`’s `invalidate_all` and `shell` lists select the full gate. Nightly's Linux x86_64 `gate` job runs `just ci --all --no-cache --no-phases` daily. Use `just test <crate>...` to test specific crates and `just --list` to see all recipes.

On Windows, which has no Nix, run `just` from Git Bash with the tools the Nightly `windows` job pins on PATH. The merge queue gates on Linux only, so a Windows `just ci` pass does not replace the Linux one.

## Rattle

The root `snek.toml` pins the release, compiler, standard library and default test targets. Put a crate's `snek.toml` beside its `src/` under `rattle/` or inside a `kodecs-*` package. The recipes present `kodecs-foo` to snek as `rattle/kodecs_foo`. For Git builds, run `python just/rattle.py emit <program> <output-dir>` from the workspace root to translate verified MIR in either layout. Keep `#![total]` and `#![never_panics]` on the native `.rt` core. The proof covers Rattle MIR. Test the generated Rust and thin Rust shell separately.

After editing Rattle, run `just rattle-prove` on x86-64 or ARM64 Linux (such as `azure-arm`) and commit the updated `mir/` records with the sources. `just rattle-check` verifies cached or public HTTPS objects against those records. For an unpublished digest, the Linux queue proves it locally. Only the protected main release uploads MIR.

On a non-proving host, copy the matching `*.rpkg.zst` and any `*.lines` files from the prover's `${XDG_CACHE_HOME:-$HOME/.cache}/snek/mir/` to the same cache directory locally. Leave the `seen*` files behind so `just rattle-check` rechecks the bytes. Run it before building. `just rattle-package` temporarily materializes `src/generated/` and checks and tests the unpacked crates offline without snek.

When porting or writing Rattle crates, file GitHub issues for any improvements you want in the Rattle language, compiler, stdlib, SIMD/intrinsics, or prover on `kixel-ai/rattle`, and for `snek`, translation (`mir2rs`, `mir2llvm`, `snek js`), FFI, or packaging improvements on `kixel-ai/snek` (include the `moq-dev/kodecs` crate/PR, concrete use-case, and any workaround).

# Rules

- No crate here depends on a MoQ crate or MoQ concept; code that needs one stays in moq-dev/moq. A crate moq-dev/moq publishes that is itself useful without MoQ, such as `kio`, doesn't count.
- New pure-Rust crates (codecs, containers, and sans-IO protocols) are written in native Rattle via `snek`, with thin Rust shells only where `cfg`, FFI, OS/async glue, or crates.io packaging requires it; published crates.io tarballs must build offline with plain `cargo` and no `snek`. Linux `dlopen`/ioctl driver crates (`kodecs-alsa`, `kodecs-pipewire`, `kodecs-v4l`, `kodecs-vaapi`, `kodecs-nvenc`) stay thin Rust FFI wrappers (using Rattle for pure parser/state cores only where useful).
- A change spanning both repositories lands here first. Develop it in moq-dev/moq with a `[patch.crates-io]` override that never lands, then bump the published version there.
- Tests that need a GPU, `vivid`, `vicodec`, or live loopback peers stay `#[ignore = "requires ..."]` (the merge queue runs none) and fail rather than returning early when their prerequisite is missing; when changing FFI, hardware, H.264, or interop code, also run the matching hardware or Nightly recipe from `just --list` when the host has the prerequisite (otherwise note the gap in the PR).

## kodecs-h264

- Clean room: work from the ITU-T H.264 spec, papers, and permissively licensed code such as OpenH264 and edge264, keeping any copied code's notice. Never read x264, FFmpeg, or other copyleft codec source while writing `kodecs-h264` code; benchmarking and testing against them is fine.
- `unsafe` lives only in the wrappers around handwritten SIMD kernels, each stating the memory contract its kernel relies on, and in the private runtime that `mir2rs` generates from the crate's Rattle program. Tests force each kernel, including both the SSE2 and AVX2 paths of the generated runtime, and compare it bit for bit with a scalar twin.
- Verus stays on its present surface: the parsers of untrusted bytes and reference plane layout. Reference picture management (`src/dpb.rt`), the CABAC engine, and motion compensation are proven in Rattle. Add no raw-pointer kernel contract in Verus: prove a kernel in Rattle instead. Conformance streams, fuzzing, and sanitizers check the rest.
- Decoder output matches the reference bit for bit. A stream outside the decoder's scope (progressive 8-bit 4:2:0 up to High profile) fails with an error, never a guess.

# Upstreams & Downstreams

- **Upstreams**: `kixel-ai/rattle`, `kixel-ai/snek`, `kixel-ai/rind`, `kixel-ai/klaw`, `kixel-ai/swole`, and `kixel-ai/quest`.
- **Downstreams**: `moq-dev/moq` (crates.io) and `kixel-ai/kixel.ai` (private).

Quests: before any work, run `quest context` and follow it, or read https://github.com/kixel-ai/quest/blob/main/docs/context.md where `quest` is not installed, unless this session already holds its rules.
